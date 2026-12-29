<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0033: Nobody borrows a list or a map while machine code runs

**Status:** accepted and built, 2026-12-28 (cig-script#388, S5: experiment E19, idea I146).

## Context

A script's list or map lies in a cell that Rust guards: whoever reads it says so, whoever writes it says so, and a second one that comes in between is refused. Machine code reads and writes the same memory without the guard. So since decision 0025 it looked at the guard's word first, each time it met an object, and left where somebody had the object open.

Nobody ever had. The word was zero every time it was looked at, in every program we have. After each call a body asks its objects anew, so this was one question of three that an object costs.

## The decision

**The runtime promises it, and machine code doesn't ask.** From interface 13 on no list and no map is borrowed while a body runs. cig keeps to that by the way it's written:

- What runs a script's function needs the interpreter, and nothing that holds a list or a map open has it. A builtin that calls back (`map`, `sort`, `each`) copies the items first.
- A loop over a list or a map holds nothing while its body runs, on either engine.
- A function of the runtime that machine code calls has closed what it opened when it returns. The ones that go back into the script open nothing.
- Values that are dropped run no code of the script's.

A program that has cig built in could hold a list open and call a function of the script's. If it hands cig machine code to run, it has to keep the promise too, and the runtime's documentation says so where machine code is handed over (cig-script's decision 0034).

The older way of making a body still asks. It makes the few functions that the picture of the frame has no form for.

## What it gives

A trial with the questions taken out, quick builds, on top of 0032: 0.949 of the instructions and 0.969 of the cycles over five programs of Are We Fast Yet (Queens 0.923, Permute 0.959, Towers 0.973, Bounce 0.982, List 1.008), and 0.91 to 0.99 of the code. What it gives with the two others is in [0036](0036-machine-code-fills-what-the-runtime-makes.md).

## What was considered

- **Asking once for each body.** An object may be anybody's after a call, so the answer would be as old as the question.
- **Asking at the way in.** What a body will meet isn't known there.

## How it's held

- A build that audits itself looks at the word wherever a body first looks into an object, and stops if it isn't zero. The suite runs all its programs that way, those with builtins that call back among them.
- A review of every borrow in the runtime, and of every way from there to a script's function. It found none, and one place that showed a map while it was being written: `m.inc("me")` on a map that holds itself ended cig.

## What would undo it

A builtin that holds a list open while it calls back, because a copy is too dear. It would have to tell machine code, or go back to the question.

A list whose items lie some other way than as values (ints alone, say, for typed code) would need a question of its own. Code that takes a list for an ordinary one has to find out before it reads an item. A map needs none: its shape says it, and that's asked already.
