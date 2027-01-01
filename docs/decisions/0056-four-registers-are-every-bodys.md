<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0056: Four registers are every body's

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: cig-script's 0053 (a call hands over what its caller knows), [0011](0011-our-own-back-end.md) (cig Flint), [0016](0016-our-own-on-x86-64.md), [0038](0038-what-a-call-is-given-is-lent.md) (what a call is given is lent), [0052](0052-a-register-goes-where-it-saves-a-read.md) (which variables get registers)

## Context

Programs made of small functions spend much of their time on the way into a function and out of it. Every body needs the same four things: the context, where its registers are, how many steps are left, and its call's record. A caller has all of them at hand.

The first attempt handed them over as arguments, by the system's convention. It took away a third of the memory accesses that a call made on paper, and it gave nothing: cycles over the version before were 1.02 for List, 1.01 for Queens, 1.03 for Permute and 0.99 for Towers. What comes in an argument's register has to leave it, since the function needs that register and any call may use it. So the function stored the record at once and read it back three times. And the caller had to keep its own frame's address over the call, which it had read again from the context before.

So `permute` was written by hand in several ways, in cycles a call:

| | cycles |
|---|---:|
| as it was before | 22.6 |
| the four as arguments, with registers given out by hand | 18.6 |
| the four in registers that no body saves | 16.0 |
| and without a record, and nobody counts the calls | 14.0 |
| C++ | 6.2 |

A register that nobody saves costs nothing at either end. An argument costs a move, and a store and a load for whatever was in its way.

## The decision

### 1. The four have the same registers in every body

([`flint/emit.rs`](../../crates/cig-codegen/src/flint/emit.rs), [`flint/a64/emit.rs`](../../crates/cig-codegen/src/flint/a64/emit.rs), [`flint/loops.rs`](../../crates/cig-codegen/src/flint/loops.rs))

| | x86-64 | aarch64 |
|---|---|---|
| the context | `r15` | `x19` |
| the function's registers | `r14` | `x20` |
| the steps that are left | `rbx` | `x21` |
| the call's record | `r13` | `x22` |
| the function's own first four arguments | `rdi`, `rsi`, `rdx`, `rcx` | `x4` to `x7` |
| what came of it, and the result's word | `rax`, `rdx` | `x0`, `x1` |

When a body comes back, three of the four are what they were when it was called, and the steps are those that are left, whether it returned or stopped. Nobody saves them. A caller adds to two of them in front of the call, where the function's registers and its record are, and takes that away again behind it.

They are all registers that the system's convention leaves as they were over a call. So whatever a body has the runtime do, they're still there afterwards.

### 2. A loop that calls no body may have three of them

Code that calls has a use for all four. A loop over a list or a table of numbers has none for the context and the record, and may have none for the frame. So where a loop has more variables than registers, it gets those three, behind all the others that a call leaves, and first the ones that it doesn't use itself. What was in one goes home in front of the loop and comes back behind it. The steps' register is never given away: every turn counts.

If such a loop calls a body after all, on a way that hardly ever runs, its variables go home for that call.

### 3. The runtime comes in by a door

The runtime calls bodies by the system's convention, from Rust. So in front of each body lie 64 bytes that are such a function (`cig_native::layout::DOOR`): they save the four, take them from the arguments, call what lies behind them, put the steps into the context and bring the four back.

A function's row has the address behind the door. The runtime knows that distance and nothing else, so what bodies agree on among each other can be something else with the next compiler.

### 4. Back ends that know nothing of it

In the IR a body is a signature ([`Signature::of_a_body`](../../crates/cig-codegen/src/ir.rs)): it takes the four and its own words, and gives back two words and the four. A back end that has no registers for that gets the body as any other function ([`ir/system.rs`](../../crates/cig-codegen/src/ir/system.rs)): it takes the same arguments, gives back two words, and the steps go by way of the context. Cranelift's code is made so.

Bodies of the two kinds never meet. All bodies that machine code can call are of one build, and so of one back end.

### 5. What a call does no more

- **Nobody asks who entered a body.** It returns alike in either case (cig-script's 0053).
- **Nobody writes which record is on top,** but in front of a helper that looks at a frame. A block says it once. A loop that calls no body says it once in front of its first turn.
- **A way out says one word,** why the body stops. The steps are in their register, and whoever called knows the record.

### 6. What the same four programs showed beside

They retire six to eight instructions a cycle and mispredict almost nothing. So what counts there is how many instructions a turn or a call has.

- **To take steps and to ask whether there were so many is one operation** (`CheckedOp::Take`). It was a sum and a question about its sign. Intel's processors join a subtraction and the jump behind it if the jump asks for "less", and not if it asks for the sign. The two joined give what they have a cycle later than a subtraction alone, which a processor folds into the next one. That shows where a turn waits for more than the subtraction, and one loop of the programs at hand did: it chose between two counts of steps. It chooses the number of steps now ([0050](0050-a-question-that-only-chooses-is-no-jump.md), section 4).
- **A block lies behind the one that goes on in it,** if everybody else who leads there lies in front ([`flint/known.rs`](../../crates/cig-codegen/src/flint/known.rs)). They lay as they were filled before, and a loop whose question had been moved to its end jumped over the block behind it in each turn. Where neither way of a question lies next, the way back of the loop is the one that it jumps.
- **A turn of a loop takes the steps that it needs itself** ([`body/walk/ahead.rs`](../../crates/cig-codegen/src/body/walk/ahead.rs)). A `snuff` in the middle of it took more, so each turn took as many and gave some back.

## How it is held

- **Random functions.** An eighth of the units that hold a back end to the IR's interpreter begin with a body now. Bodies call each other the way the generator does it, and otherwise: with something else in place of the frame, the steps or the record, and with results that lie about and are used later. The test's own caller checks that every register that is its own is as it was. The 400 units of a test run showed nothing, and in a long run one in some thousands differed at first:
  - What a body gave back of its record or its frame was left as far on as the call had moved it, if only another block asked for it.
  - The steps that a function was given, asked for again as a value where two ways meet, were taken from the steps' register, though one of the ways had called a body meanwhile and other steps were in it.
  - Where a call was given something else in place of what the caller itself had been given, that came back from a home that nobody had written.
  - In a loop that had given the registers away, what a body gave back went straight into the register of the variable that it was written to next, and that variable's older word came back to it right behind.
  - In a loop whose turns end with other steps than they began with, and ask for none before, another variable got the steps' register for the first part of each turn. A body that is called there gives its own steps back in it, while what was read of the other variable is still in use. The emitters found two variables in one register and refused the function, one in 916,000, so that was never wrong code. The steps' variable meets whatever is in use behind a call of a body now, as it does where it is written. But what it had before the call isn't over there, as it is at a write: whoever takes the one for the other loses steps that are asked for later, and the last of the units by hand shows that.

  cig's own code does none of this, so no program could have shown it. Sixty-one units by hand do, and the tool that makes a unit small keeps to what a body owes its caller now.
- **An audited build** asks behind each call of a body whether three of the four are what they were, against copies in the machine's own frame, and that there aren't more steps left than before. Where a function is called it asks whether the record has the steps that came in the register, and whether its registers lie where the caller says. The caller says that in a word of the context, and which record the call has: a function that is too long to be audited has a body that says nothing, and what was said of its own call is still there when it calls another. Behind each helper it asks whether the record on top is the body's own. (Cranelift has no such registers. What it's asked behind a call would be a value held against itself, so it isn't. And all that an audit finds goes back by one way: each of the thousands of questions had one of its own. The audited build of the largest script by Cranelift had come to 65.2 MiB, where a program may have 64, and has 60.4 now.)
- **Planted mistakes:** thirty-five, each built into the compiler or the runtime and run. One of the four is something else behind a call, or while the function runs. A value that was read from the steps before a call counts for them behind it. A loop borrows a register that it has a use for itself, or borrows any though it calls a body, or takes one for a home that nobody has written. The door gives no steps back, or takes two arguments for each other. Where a function stops, the runtime looks at another record or counts other steps. Nobody says which record is on top, or it's believed in a block where nobody has said it. What comes back goes into a register that is another variable's by now. The scripts show twenty-four of them, and tests by hand ten. One changes nothing: a function that no body calls comes back like the others then, and the VM runs one of its returns for it, and any of them does the same.
- **Two of these had passed for guards that nobody needs twice.** The VM has one register more than a body has itself, both where it enters a body and where it looks at one that has stopped: a function that is called by its value lies there. No script showed what happens without either, and each seemed to stand in for the other. A method that calls itself, in a run that ends inside of it, shows both: `walk/a-method-that-calls-itself`.

## What it gives

Beside the version before it, on one core of a Core Ultra 7 255H, over many places of the stack and the heap:

| | cycles | instructions | jumps that are taken | machine code |
|---|---:|---:|---:|---:|
| Permute | 0.88 | 0.90 | 0.75 | 0.91 |
| List | 0.87 | 0.84 | 0.48 | 0.99 |
| Queens | 0.93 | 0.93 | 0.96 | 0.91 |
| Towers | 0.84 | 0.88 | 0.89 | 0.98 |
| the other eight of Are We Fast Yet | 0.98 | 0.97 | 0.95 | 0.94 |
| all twelve | 0.94 | 0.94 | 0.88 | 0.95 |
| `bench/compute`, 21 programs | 0.99 | 0.99 | | 0.96 |

Programs that hardly call anything get their part from the order of the blocks and from the steps that a turn takes. The compiler itself takes 1.03 of its instructions for all of these programs together.

## What was considered

- **To hand them over as arguments.** See above.
- **A register for the row of functions as well.** On x86-64 four of the five that a call leaves are taken now. A body that calls in a loop has one left for its own variables, and the row is read once in a function.
- **To leave out the record.** Written by hand that gives two more cycles a call. The runtime finds its way through the calls by the records, and it looks when a body stops, when a helper wants to know its frame, and when the search for rings looks for what is still held. If a body wrote its record only on its way to one of those, a call that needs none would have none. That's the next step after this one.
- **Fixed registers in Cranelift.** It has one register that can be fixed, and four are needed.
- **What lives over a loop stays in its register.** List's `tak` writes its arguments home in front of a loop that never asks for them, and reads one of them behind it. Built as a prototype and dropped. It takes three things in the back end: the registers are known behind a loop too, where ways from in front of it and out of it meet, and the one that comes out says where things are; a loop's variables stay where they are behind it; and what a loop's code doesn't touch keeps what it has. List took 0.961 of its cycles with as many instructions. Of 29 other programs none took less, NBody and `fannkuch` 1% more instructions, and cig-orchestrator had 0.995 of its machine code. To know what a loop touches the emitter made each function twice, and a build of cig-orchestrator took 1.58 times as long. By hand the same way through `tak` takes 19.4 cycles in place of 22.4. Without the third part List takes 0.994, and no other program anything.
  - **What would change it:** a count of the registers that a loop needs in place of the second pass (its most values at a time, and each variable that it reads and has no register for), and a second program that gains.
  - **What the prototype met:** where ways go round through seldom code, what each block needs has to be asked until nobody needs more. Otherwise a value isn't known where a block wants it, and the function is refused. cig-orchestrator had 0.91 of its machine code then, and that looked like a gain.

## What would undo it

A back end whose calls keep arguments in place over the function, as one that sees both functions at once can do.
