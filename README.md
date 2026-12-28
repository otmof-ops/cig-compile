<p align="center">
  <img src="docs/assets/logo.svg" alt="CigCompile" width="520">
</p>

<p align="center">
  <b>Your CigScript scripts, as programs that run with nothing installed.</b><br>
  <i>A tool from the maker of <a href="https://github.com/otmof-ops/cig-script">CigScript</a>: the same burns, plan and rollback as <code>cig run</code>, byte for byte.</i>
</p>

<p align="center">
  <a href="https://github.com/otmof-ops/cig-script"><img alt="a CigScript tool" src="https://img.shields.io/badge/a-CigScript%20tool-f97316"></a>
  <a href="https://github.com/otmof-ops/cig-compile/releases/latest"><img alt="release" src="https://img.shields.io/github/v/release/otmof-ops/cig-compile?color=f97316&label=release"></a>
  <a href="docs/commands.md#cigcompile-targets"><img alt="9 machines" src="https://img.shields.io/badge/machines-9-6b7280"></a>
  <a href="docs/roadmap.md"><img alt="stages a, b and c" src="https://img.shields.io/badge/stages-a%20b%20c-6b7280"></a>
  <a href="LICENSE"><img alt="license FSL-1.1-ALv2" src="https://img.shields.io/badge/license-FSL--1.1--ALv2-6b7280"></a>
  <img alt="installs needed: 0" src="https://img.shields.io/badge/installs%20needed-0-2ea44f">
</p>

A script is easy to write and awkward to hand over. Whoever runs it needs
the interpreter, the right version of it, and a reason to trust both: a
Python script needs Python, and a CigScript script needs `cig`. On a
server you don't own, a friend's laptop or a fresh CI runner, that is the
part that goes wrong.

**`cigcompile` makes the script a program.** One file, for any machine cig
is released for, that runs with nothing installed. The program is cig
itself, of the version this compiler pins, with your checked script sealed
onto its end, so it does exactly what `cig run` does: the same burns, the
same plan from `--dry-run`, the same journal, and the same undo. The
differential suite holds every script CigScript carries to that, byte for
byte, on every pull request.

<p align="center"><img src="docs/assets/stages.svg" alt="The script is checked, then appended to cig of the version this compiler pins, the runtime held to its sha256; the one file runs on every machine cig is released for. Stage A, the bundle, is shipped; a bytecode VM is next, then native code and types." width="820"></p>

## Thirty seconds

```sh
cigcompile build tidy-downloads.cig          # one file: ./tidy-downloads
./tidy-downloads --dry-run ~/Downloads       # the plan; nothing changes
./tidy-downloads ~/Downloads                 # for real, every move journaled
./tidy-downloads --unburn-last 1             # changed your mind: everything back
cigcompile build tidy-downloads.cig --target universal2-apple-darwin   # one program for every Mac
cigcompile verify tidy-downloads             # each part is what a build writes
```

[Getting started](docs/getting-started.md) walks through it in ten
minutes, install included.

## See it run

[`tidy-downloads.cig`](https://github.com/otmof-ops/cig-script/blob/main/examples/tidy-downloads.cig)
is one of CigScript's own examples: it sorts a folder's loose files into
folders by kind. Built into a program, it plans, runs, proves what it is,
and puts everything back, with no cig on the machine:

<p align="center"><img src="docs/assets/terminal.svg" alt="cigcompile build tidy-downloads.cig makes one program; the program shows its plan with --dry-run, moves five files for real, cigcompile verify finds every part as a build writes it, and --unburn-last 1 puts every file back" width="820"></p>

## What you get

| what you get | how |
|---|---|
| one file, nothing installed | a program is cig with your script appended: it needs no cig, no runtime and no network |
| every machine cig is released for | `--target` builds for Linux (x86_64, aarch64, arm), macOS (each, or one universal program), Windows (x86_64, aarch64) and FreeBSD, from any machine |
| what `cig run` does, exactly | burns, `--dry-run` plans, journals, rollback, the four kinds of no and every explain page are cig's own; the differential suite proves it |
| an undo inside the program | `--unburn-last N`, `--unburn-since AGE` and `--unburn-to <run>` put back a stretch of the program's own runs, and leave other programs' alone |
| programs you can check | `cigcompile verify` holds the runtime to the sha256 this compiler pins, the script to its record and the whole file to a rebuild; `--sign` adds an SSH signature, `--pass` a pass naming the machine that built it, `--sbom` a CycloneDX SBOM, and `audit` reads the hardening from the headers |
| the same bytes everywhere | the same script, compiler and runtime make the same file on any machine; CI builds one script on five runners and compares them |
| ready to ship | `--emit oci` makes a scratch image of one file, `--emit deb` a Debian package, and `package --brew` or `--scoop` a Homebrew formula or a Scoop manifest |
| all or nothing | a build that signs, writes an SBOM or a package stages every output beside `--out` and moves them into place together, or leaves what was there |
| quick rebuilds | a rebuild that changes nothing touches nothing, in about a millisecond; `--watch` builds again on every save |
| a look inside | `--emit cir` prints the verified IR, `--remarks` says what each pass did, and `--timings` where the build's time went |
| the numbers | `cigcompile bench` runs 29 programs interpreted and compiled, beside Python, Node and Rust ([BENCHMARKS.md](docs/BENCHMARKS.md)); a stage `b` program against `cig run` and five other languages is [how fast a program runs](#how-fast-a-program-runs) |

## How fast a program runs

25 of the benchmark set's 29 programs, built on cig 1.24.0 and timed on one machine beside `cig run` and the same programs written in Python (all 25), JavaScript (24), Lua (21) and Rust (8), every run's output checked. Every number here is made from the run's raw samples by a script and made again by a second one written apart from it ([the paper](docs/BENCHMARKS-2026-11-15.md)). A cell is the geometric mean, over the compute programs both have (21 at most), of the program's median time divided by the other's, so under 1 means faster; in brackets, how many of those programs it was faster, level and slower on:

| time ÷ theirs | Lua | LuaJIT `-joff` | LuaJIT | CPython | Node | Rust |
|---|---:|---:|---:|---:|---:|---:|
| `cig run` | 4.03 (1/2/15) | 5.66 (1/0/17) | 10.6 (1/0/17) | 1.56 (4/0/17) | 1.65 (9/0/11) | 67.5 (0/0/6) |
| stage a | 3.77 (3/1/14) | 5.30 (2/1/15) | 9.95 (2/0/16) | 1.44 (4/1/16) | 1.53 (9/0/11) | 63.4 (0/0/6) |
| stage b | 1.97 (4/0/14) | 2.77 (3/0/15) | 5.20 (2/0/16) | 0.82 (12/2/7) | 0.84 (10/1/9) | 26.2 (0/0/6) |

- **A stage `b` program** (`cigcompile build --stage b`, the script's bytecode on cig's VM) takes 0.52 of `cig run`'s time, faster on all 21, and 0.82 of CPython 3.13's; it starts in 3.7 ms, where CPython takes 13.5 ms.
- **A stage `a` program** (`--stage a`, and what a build makes of a script that does not lower) runs on the interpreter as `cig run` does (0.93 of its time).
- **A build with no `--stage` makes the fastest of the three it can**: stage `c` where the target loads native code, its runtime runs it and something of the script compiles to it, else stage `b`, else stage `a`.
- **Lua is faster**: a stage `b` program takes 1.97 times Lua 5.4's time and 5.20 times LuaJIT's.
- **Stage `c`** (since 0.6.0: a build with no flag makes it wherever it can) adds native code for a script's loops, for the lists and records they work on and for its functions on numbers, where the compiler counts that as coming out ahead. Measured on 2026-11-26, both built from `main`, on another machine than the table above ([the paper](https://github.com/otmof-ops/cig-script/blob/main/docs/BENCHMARKS-2026-11-26.md)):

  | program | stage b, ms | stage c, ms | stage c ÷ stage b | Lua 5.4, ms | CPython 3.12, ms |
  |---|---:|---:|---:|---:|---:|
  | `mandel` | 23.9 | 4.3 | 0.18 | 15.6 | 52.3 |
  | `fib` | 9.3 | 2.7 | 0.29 | 4.2 | 12.4 |
  | `fannkuch` | 28.7 | 9.3 | 0.32 | 22.2 | 32.8 |
  | `loop` | 4.9 | 2.6 | 0.52 | 4.1 | 21.2 |
  | `nbody` | 56.5 | 32.8 | 0.58 | 28.2 | 82.3 |
  | `sieve` | 20.8 | 14.4 | 0.69 | 11.2 | 24.8 |
  | `richards` | 5.2 | 4.4 | 0.86 | 2.4 | 10.6 |

  Over the compute programs a stage `c` program takes 0.94 times Lua 5.4's time (stage `b`: 1.31), 0.45 of CPython 3.12's (stage `b`: 0.60) and 1.79 times LuaJIT's (stage `b`: 2.48). In the run before, fifteen hours earlier on the same machine and the same core, before the VM counted a loop turn's steps in one instruction and ran a loop over a list itself, and before a loop's scratch registers were freed once, it took 0.98 times Lua's time and 0.48 of CPython's. 14 of the 21 compute programs have native code, and over all 21 a stage `c` program takes 0.76 of its stage `b` time: faster on 9, level on 9, and slower on 3. The three that come out slower are `maps`, `strings` and `words` (1.04, 1.03, 1.05), which were level in the run before: timed alone, `maps` and `words` are 1.05 and 1.05 of their stage `b` time and `strings` is at the 3% line. Their loops are strings and dictionary lookups, which the runtime does for the native code one call at a time; what moved them is being separated ([#117](https://github.com/otmof-ops/cig-compile/issues/117)). A loop whose work is calls is not faster yet and runs as stage `b` does.

Whole processes, start-up included: the table at the top on a 2018 laptop on battery, with cig 1.24.0 as released; stage `c`'s on a 2025 laptop on mains power, every process pinned to one core.

## Measuring

`cigcompile bench` times the 29 programs of the set, interpreted and compiled, from fresh folders: output first (a wrong one gets no time), then the median, p10, p90 and CV of each side, and `--ref` beside Python, Node and Rust, each named with its version or said to be not installed.

```sh
cigcompile bench --ref --markdown              # the table, references and all
cigcompile bench --json > main.json            # keep a result (it carries every sample)
cigcompile bench --alloc ./cig-runtime-alloc   # allocation counts, from a runtime built with --features alloc-count
cigcompile bench --against main.json           # the regression gate: exit 1 on a real slowdown
cigcompile bench --trend history               # the nightly trend gate over a folder of dated results
```

A pull request fails on a non-noisy benchmark more than 5% slower than `main`'s or the set's geometric mean more than 2% slower, each by a Mann-Whitney test, so noise does not fail it; and on the memory a benchmark touches or its allocations more than 10% over. The nightly keeps the trend and fails after five slower nights. [BENCHMARKS.md](docs/BENCHMARKS.md#the-gates) has the rules and the tests.

## Guides

| guide | read it when you want to |
|---|---|
| [Getting started](docs/getting-started.md) | install cigcompile, build your first program, and run it where there is no cig |
| [Shipping a program](docs/shipping.md) | sign it, check it, give it an SBOM, or make an image, a `.deb`, a formula or a manifest of it |
| [Commands](docs/commands.md) | look up any command, flag, exit code, environment variable or file cigcompile keeps |
| [Troubleshooting](docs/troubleshooting.md) | understand an `E10xx`, or a build that won't go |
| [How it works](docs/how-it-works.md) | read the compiler's insides before you change them |
| [Roadmap](docs/roadmap.md) | see the stages to come, and how a request gets there |
| [Benchmarks](docs/BENCHMARKS.md) | read the numbers, and run them yourself |
| [The backend decision](docs/decisions/0001-backend.md) | see why stage A is a bundle, and what B, C and D will be |
| [Payload format 2](docs/decisions/0004-payload-format-2.md) | see what a program's payload becomes for bytecode, archives, own flags and provenance |
| [What goes native first](docs/decisions/0005-what-goes-native-first.md) | see how stages C and D start: typed specializations compiled ahead of time, entered from the VM |
| [Native code in a program](docs/decisions/0006-native-code-in-a-program.md) | see where native code lives in a program, how it is loaded and called, and how it leaves |
| [Where the pieces live](docs/decisions/0007-where-the-pieces-live.md) | see which crate holds the inference, the code generator and the loader |
| [Native code on the VM's frame](docs/decisions/0008-native-code-on-the-vms-frame.md) | see how every function gets native code: it runs on the VM's frame, and the bytecode goes on wherever it stops |
| [How cig-cherry runs](docs/decisions/0009-how-cig-cherry-runs.md) | see why the compiler `cig cherry warm` starts is an executable of its own, and what it compiles |
| [The stage a build makes](docs/decisions/0012-the-stage-a-build-makes.md) | see what a build with no `--stage` picks, and why `--stage c` is native code or an error |
| [Guesses in the generator](docs/decisions/0010-guesses-in-the-generator.md) | see which guesses native code is compiled with from what a script was seen to do, where a held one leaves, and how a profile comes in |
| [A value inside a value](docs/decisions/0013-a-value-inside-a-value.md) | see how native code reads `rows[i].x` and `grid[y][x]` where they lie, what it keeps of a row from one statement to the next, and what ends that |
| [A call that is seldom made](docs/decisions/0014-a-seldom-call-keeps-the-registers.md) | see why native code keeps its values in registers over the calls it hardly ever makes, and which calls those are |
| [cig Flint, cig's own back end](docs/decisions/0011-our-own-back-end.md) | see how cig came to make its own machine code, what each step of it showed, and what was tried and is not there |
| [Flint on x86-64](docs/decisions/0016-our-own-on-x86-64.md) | see the gates it passed against Cranelift before it became the default there, with their measurements |
| [A small function where it is called](docs/decisions/0017-a-small-function-is-written-where-it-is-called.md) | see which calls native code writes out where they are made, what that gives a loop, and who makes the call when it cannot go on |
| [A function and what it calls as one](docs/decisions/0018-a-function-and-what-it-calls-as-one.md) | see how a function that works on lists and maps is compiled where a loop calls it, how its arguments are lent to it, and how the bytecode goes on in the middle of one |
| [A call through a value](docs/decisions/0019-a-call-through-a-value-is-written-for-the-functions-it-had.md) | see how a call of a function that is a value is compiled for the functions a run saw there, and how machine code reads what a closure captured |
| [A push, and fields of several shapes](docs/decisions/0020-a-push-without-copies-and-fields-of-several-shapes.md) | see how a push hands its value over without a copy, and how a field is read where records of several shapes meet |
| [Machine code that no rule asked for](docs/decisions/0021-machine-code-no-rule-asked-for.md) | see how a script's runs try a function the compiler's own rule left out, and keep it where it's faster |
| [Lists, maps and counts](docs/decisions/0025-machine-code-looks-for-itself.md) | see how machine code reads lists and maps where they lie and counts who holds a value, and what it leaves to the runtime |
| [One plan for a module](docs/decisions/0026-one-plan-for-a-module.md) | see how machine code calls machine code, and how a build settles which functions are worth it, all of them together |
| [Texts](docs/decisions/0027-texts-in-machine-code.md) | see how machine code compares two texts where they lie, and one of the program with its bytes in the code |
| [Methods, lengths and numbers](docs/decisions/0028-methods-lengths-and-numbers.md) | see how machine code calls a function that lies in a map, and what `len` and ten functions on numbers cost now |
| [Following functions](docs/decisions/0029-the-plan-follows-functions.md) | see how a build finds out whom a call through a value reaches, how often each function is called, and what that decides |
| [A picture of the frame](docs/decisions/0030-a-body-is-made-from-a-picture-of-its-frame.md) | see how machine code asks each thing once, when it counts a value, and where it goes on when a value isn't what was expected |
| [Declared types](docs/decisions/0022-declared-types-are-guesses-that-are-checked.md) | see how a `.cigar` file's types reach the machine code: as guesses, each behind a compare, so that a type that lies is caught |
| [Flint on aarch64](docs/decisions/0024-our-own-on-aarch64.md) | see what it took on two kinds of ARM processor, with the measurements of both |
| [Stage `c` on Windows and macOS](docs/decisions/0023-stage-c-on-windows-and-macos.md) | see why the machine code is the same bytes on every system, what Windows asks of it, and how each system is held to that |
| [Research notes](docs/research/README.md) | read what 17 studies of other compilers propose for cigcompile, and what cig's own VM was measured doing |

## Get help, ask for things, pitch in

| you want to | go here |
|---|---|
| get unstuck building or shipping a program | [a guidance request](https://github.com/otmof-ops/cig-compile/issues/new?template=guidance-request.yml) |
| build for a machine or an output it doesn't make yet | [a target request](https://github.com/otmof-ops/cig-compile/issues/new?template=target-request.yml) |
| get something your other compiler does better | [a quality-of-life request](https://github.com/otmof-ops/cig-compile/issues/new?template=qol-request.yml) |
| report something that went wrong | [a bug report](https://github.com/otmof-ops/cig-compile/issues/new?template=bug-report.yml) |
| report a problem in the language itself | [CigScript's issues](https://github.com/otmof-ops/cig-script/issues) |
| report a security problem | [SECURITY.md](SECURITY.md), never a public issue |
| send a fix | [CONTRIBUTING.md](CONTRIBUTING.md) |

[SUPPORT.md](SUPPORT.md) says what happens after you ask.

## Install

cigcompile is installed by [ciginstaller](https://github.com/otmof-ops/cig-installer),
which checks every download against the release's published sha256 and
attestation before it puts anything on your machine:

```sh
ciginstaller install pack builder     # cigcompile with the rest of the builder's tools
ciginstaller install carton           # or the whole carton, the family at one tested version
cigcompile --version
```

No ciginstaller yet? [How to get it](https://github.com/otmof-ops/cig-installer#install)
is at the top of its README; once it has a release, that page shows its
bootstrap script. Keeping cigcompile current and removing it are the
installer's too: `ciginstaller update`, and `ciginstaller uninstall
cigcompile`. `ciginstaller doctor --tools` checks this machine, and
includes what cigcompile can see of its own state.

To build cigcompile from a checkout instead, see
[CONTRIBUTING.md](CONTRIBUTING.md).

The compiler needs nothing else: the first build for a machine fetches
cig's release for it, once, and holds it to the sha256 this compiler was
built knowing. `cigcompile fetch --all` does that ahead of time, for a
machine that builds offline. Releases keep their assets (`cigcompile-<version>-<machine>`,
each with a `.sha256`), the `LICENSE`, `NOTICE`, `THIRD-PARTY-NOTICES.md`
and the SBOM beside them; they are what the installer reads.

**`cig-cherry`,** the compiler `cig cherry warm` starts, is an asset of its
own, `cig-cherry-<version>-<machine>` (with `.exe` for Windows), for every
machine cig loads native code on: Linux on x86-64 and aarch64 since 0.6.0,
and macOS on both and Windows on x86-64 from the release after it. A run
that warms its script by itself starts it too, so that happens where this
file is. cig looks for it on `PATH`
and then in the `bin` folder of its home, and it works with the one cig its
release pins (`cig-cherry --versions` names it). ciginstaller does not
install it yet
([cig-installer#79](https://github.com/otmof-ops/cig-installer/issues/79)).

## Where it runs

Programs run on the nine machines `cigcompile targets` lists: Linux on
x86_64, aarch64 and 32-bit ARM, macOS on each architecture or as one
universal program, Windows on x86_64 and aarch64, and FreeBSD on x86_64.
A Linux program runs on any Linux, because its runtime is static. CI runs
each program on a runner of its own machine, the universal one on both
Macs; 32-bit ARM Linux and FreeBSD programs are built and checked there,
not run. The compiler itself is released for the same machines.

## Limits, honestly

- **A program carries cig whole.** A compiled hello is the size of cig
  itself ([measured](docs/BENCHMARKS-2026-11-15.md#cigcompiles-own-suite)). A runtime that is only what a
  program uses waits on the crate split ([#1](https://github.com/otmof-ops/cig-compile/issues/1),
  [#4](https://github.com/otmof-ops/cig-compile/issues/4)).
- **A program is native code only on a runtime that runs it.** A build
  with no `--stage` makes the fastest program it can
  ([how fast](#how-fast-a-program-runs)): the script's bytecode on cig's
  VM, and native code beside it where the target loads it and the
  runtime runs stage `c` programs, as cig's release has on Linux since
  1.26.0 and will on macOS and Windows from the next one on. On a runtime
  that does not, the build makes a stage `b` program and says so in a
  note. Where native code cannot be had,
  `--stage c` is refused (`E1011`), never answered with a stage `b`
  program ([stages](docs/commands.md#stages)).
- **Native code is for what it makes faster.** Stage `c` (since 0.6.0)
  compiles the loops and functions that work on numbers, lists, records
  and maps, with a small function written in where it's called, on Linux
  and macOS and on Windows on x86-64. A loop that mostly has the runtime
  work for it (it builds text, matches a pattern, runs a command) is left
  to the bytecode, which runs it as fast; it runs as stage `b` does
  ([#32](https://github.com/otmof-ops/cig-compile/issues/32),
  [native code on the VM's frame](docs/decisions/0008-native-code-on-the-vms-frame.md)).
- **The box is Linux's.** A program's boxed hop is refused or falls back
  elsewhere, as `cig`'s is (`E777`, `E763`).
- **Signing is SSH's.** Apple Developer ID and Windows Authenticode need
  identities you hold, and are a separate step.

Each of these is on the [roadmap](docs/roadmap.md).

## Part of CigScript

CigCompile compiles CigScript, the language at
[otmof-ops/cig-script](https://github.com/otmof-ops/cig-script), and it is
built on it: it reads, checks and lowers a script through the `cigscript`
library of the version it pins, and the programs it makes are cig of that
version with the script inside. The lexicon, the rules the kernel keeps and
the payload format a program carries ([PROGRAMS.md](https://github.com/otmof-ops/cig-script/blob/main/docs/PROGRAMS.md))
are there. Later, CigarScript will compile here too.

The package builds a second executable for cig's own use, **`cig-cherry`**:
`cig cherry warm` starts it to compile a script's hot code with the code
generator stage `c` uses. It has two commands. `bodies` takes a bytecode
module on standard input and writes the module's bodies as a stage `c`
section on standard output. `entries` takes a script's text and writes the
section a stage `c` program would carry for it: typed entries (functions
compiled whole for their argument types), their sites, and the bodies. It
lowers the text as `cig run` does and names the module that made in the
section's footer, so a cig takes the answer only when that is the module it
keeps. Either command takes a profile of the module after its input
(`--profile <N>`: what earlier runs saw at each instruction), and then
compiles the bodies with guesses of the types it holds; with none, its
answer is what it was. Its command line is in
[Commands](docs/commands.md#cig-cherry). The differential suite runs every
script that way too, warmed and then under `cig run`, holds each run to the
tree-walker, and counts the runs that loaded native code and the runs that
called a typed entry
([how it works](docs/how-it-works.md#the-differential-suite)).
Measured on the 25 compute programs, a warmed script runs what its stage
`c` program runs: a stage `c` program executes 0.99 of the warmed run's
instructions over the 13 programs that have loops to compile, the 1%
being its shorter start. `fib`, whose gain is a typed entry, was the
exception until `warm` asked `entries` for it: warmed now it executes 0.071
of its cold run's instructions, and 1.007 of its stage `c` program's
([decision 0009](docs/decisions/0009-how-cig-cherry-runs.md#the-first-measurements-2026-12-04)).

## Licensing

- **Code** (`src/`, `tests/`, `bench/`, `ci/`, `fuzz/`): **source-available, not open source.** Under the
  [Functional Source License, version 1.1, with an Apache-2.0 future license
  (FSL-1.1-ALv2)](LICENSE). The Open Source Initiative does not count it as an
  open source license, and this project does not call it one.
  - *What you may do.* Use it, including inside a company for its own work;
    read it, study it, change it and share it with the license attached; and
    help others use it. The source is here for all of that.
  - *What you may not do.* Make it available to others in a commercial product
    or service that substitutes for it or does the same job. Selling it, or
    selling access to it, is the clear case.
  - *It becomes Apache-2.0.* Each version converts to
    [Apache-2.0](LICENSES/Apache-2.0.txt) two years after it is made
    available.
  - *Earlier releases.* Every release through v0.3.0 was made under Apache-2.0 and stays under it. [LICENSING.md](LICENSING.md)
    lists which versions carry which license.
- **Documentation** (`docs/`, this README and the other guides at the root):
  [CC BY 4.0](LICENSES/CC-BY-4.0.txt). Reuse and adapt with credit.
- **The programs it makes.** A program is cig with your script appended. Your
  script stays yours, under whatever license you give it, and nothing in this
  repository's license reaches it. The cig inside the program is CigScript's:
  Apache-2.0 for cig releases through v1.20.0, FSL-1.1-ALv2 after that. Whoever
  passes a program on gives the recipient the LICENSE and
  [NOTICE](https://github.com/otmof-ops/cig-script/blob/main/NOTICE) of the cig
  version it embeds, as that license asks of any copy. Whether a given program
  is a Competing Use of cig is decided by the License's own text; this README
  does not change it. [docs/shipping.md](docs/shipping.md) has the details.
- **The name.** CigCompile and cigcompile are trademarks of Jay Taylor, as
  CigScript is. A fork needs a name of its own;
  [TRADEMARKS.md](TRADEMARKS.md) says what is free to do and what to ask about
  first.

Crates compiled into cigcompile are listed in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), each under its own
permissive license. [REUSE.toml](REUSE.toml) maps every path to its license.
Contributions come in under the contributor agreement; see
[CONTRIBUTING.md](CONTRIBUTING.md). Security reports:
[SECURITY.md](SECURITY.md).

