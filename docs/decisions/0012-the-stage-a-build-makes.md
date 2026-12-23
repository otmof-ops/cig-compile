<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0012: The stage a build makes

- Status: accepted
- Date: 2026-12-22
- Issues: otmof-ops/cig-script#339 (phase 1, point 5), [#31](https://github.com/otmof-ops/cig-compile/issues/31)
- Related: [0001](0001-backend.md) (the stages), [0006](0006-native-code-in-a-program.md) (native code in a program), [0008](0008-native-code-on-the-vms-frame.md) (what the plan compiles)
- The number 0011 is kept for [#144](https://github.com/otmof-ops/cig-compile/issues/144), which names it.

## Context

A program is made at stage `a` (its script on the tree-walker), `b` (its
bytecode on the VM) or `c` (that, with native code). A build with no
`--stage` made stage `a`, "until stage `b` passes its speed gates", so
that nobody got a slower program without asking. And `--stage c`, where
the runtime ran no native code, made a stage `b` program and said so in
one note.

What is known now:

- **No program is slower at stage `b` than at stage `a`.** Over the 21
  compute programs a stage `b` program takes 0.48 of `cig run`'s time on
  the tree-walker, faster on all 21, and a stage `c` program 0.36 (cig's
  `docs/BENCHMARKS-2026-11-25.md`). By the plan's own figures a stage
  `c` program is never slower than its stage `b` program.
- **The three do the same thing.** The differential suite holds every
  stage to `cig run`: output, exit, files, journal, and the step a budget
  stops at. It runs on every pull request and, on new programs, every
  night.
- **The default was the slowest way to run a script,** and the way to
  ask for the fastest gave a slower one without failing: a build with
  `--stage c` and the fetched runtime took 1.72 of Lua's time, where a
  runtime that runs native code gives 1.01 (otmof-ops/cig-script#339).
  The cause is the release's age and not its C library
  (cig-script's `docs/research/released-runtimes.md`).

#31 set its gate at three times the tree-walker. Stage `b` is at two, and
at 1.6 times CPython, which the gate was a stand-in for. A gate that
keeps every user on the slowest path until the faster one is three times
faster costs more than it protects.

## The decision

1. **A build with no `--stage` makes the best stage that can be had:**
   `c` where the target loads native code, the runtime runs it and
   something in the script gains from it; else `b` where the script
   lowers; else `a`. The line a build prints names the stage.
2. **It says why only where there is something to do about it.** A
   script that does not lower is named with the construct, as before. A
   runtime that runs no native code, on a target that could, is named
   with the way to get one that does. A target with no native code, and a
   script with nothing to gain, are not a fault and get no note.
3. **`--stage c` is a program with native code, or an error** (`E1011`):
   the target loads none, or the runtime runs none. Nothing is written.
   The message names which, and a way out that works.
4. **A script in which nothing gains is not an error under `--stage c`.**
   The compiler weighed it and found its bytecode as fast, so the user
   has the program they asked for: the fastest this compiler makes. A
   folder of programs builds with one flag though one of them has no
   loop. The note stays.
5. **`--stage a` and `--stage b` are what they were:** for tests, for
   comparisons, and for a reader who wants a program with one body.
6. **The compiler knows which stages the release it pins runs**
   (`src/digests.rs`), so that it never sends a user to fetch a runtime
   that would not help, and `cigcompile targets` says the stage a build
   gets on each target.
7. **No program carries bytecode its runtime cannot read** (2026-12-23).
   This repository's `main` pins cig's source between two releases of
   cig, and that source has the version of the release before it. When it
   changed its bytecode (format 3), a plain build still took the release's
   runtime, whose version matched, and the program ended at its start with
   `E1050`. A cig now says which bytecode it reads beside its stages, and
   a build asks. On a runtime that reads another one, the best stage that
   can be had is `a`: the program works, and a note says why it is not
   more and which runtime gives more (point 2). `--stage b` and `--stage
   c` are `E1012`. In a release it cannot happen, and a test says so where
   the pin is a tag.

## What stays exact

- **The program does the same thing** at every stage. That is the suite's
  to hold, and it holds it on the stage a build now makes by itself.
- **The same inputs give the same bytes.** The stage is a function of
  the script, the target and the runtime, and the record says it.
- **A damaged program is refused** (`E1050`) and never falls back from its
  bytecode to its script.

## What it costs

- A program carries its bytecode beside its script, and native code
  where it has any. The record's `opt` and the sections are what they
  were at that stage.
- A build lowers the script, and compiles what gains. The largest script
  measured, cigo's `orchestrate.cig` (948 KB, 1,038 functions), builds in
  1.7 s at stage `c` and 1.3 s at stage `b`, where stage `a` took 0.3 s.
  `nbody` builds in 0.20 s against 0.08, and a script with nothing to
  compile in the time it did (a laptop, one core, 2026-12-22).
- On a runtime that runs no stage `c`, a build with no flag compiles the
  script all the same, to know whether the runtime is what stands between
  it and native code, and drops the code. For a build that fetches its
  runtime that ended with the pin of cig 1.26.0, whose release runs
  stage `c`.
- A user who builds with cigcompile's next version gets another program
  from the same script than from the last. It says the same things,
  sooner.

## Weighed and not taken

- **Keeping stage `a` until stage `b` is three times as fast** (#31's
  gate). Above.
- **A note, and no error, for `--stage c` on a runtime that runs none.**
  It is what let the slowest path pass for the fastest. A flag that names
  a stage is a request, and a build script does not read notes.
- **An error with no flag on such a runtime.** Nothing was asked for, and
  the stage `b` program is right.
- **A glibc runtime beside the musl one, for native code.** The musl build
  runs native code, faster than the glibc build does, and its programs
  start on any Linux.
- **Choosing by a profile at build time.** That is the next step of
  cig-script #339, not this one: a build is handed no profile yet.

## Done when

- [x] A build with no flag makes stage `c` where it can be had, `b` or `a`
      elsewhere, on every target CI builds for.
- [x] `--stage c` is native code or `E1011`, with nothing written.
- [x] The release cigcompile pins runs stage `c`, so that the fetched
      runtime gives it by default (cig 1.26.0, cigcompile 0.6.0).
- [ ] The `auto` gate holds the default build to the best of every path.
      It reports on every pull request and every night; it fails none
      until its known gaps are measured on the runners it runs on.
