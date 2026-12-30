<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0008: Native code for every function: it runs on the VM's frame, and the bytecode goes on wherever it stops

- Status: accepted, 2026-11-24. Revisited with its numbers when each step below lands; the first bodies changed three things, which [the last section](#what-the-first-bodies-showed-and-what-changed) records.
- Issues: #32 (stage C), #34 (stage D), #35 (values), #33 (the optimizer), #40 (hardened programs); otmof-ops/cig-script#256 (cig-cherry)
- Research: [study 04](../research/studies/04-spidermonkey-cacheir-and-warp.md) (entries 9 and 17), [study 12](../research/studies/12-v8-and-javascriptcore-tiers.md) (entries 8 and 11), [study 03](../research/studies/03-wasmtime-ahead-of-time-and-winch.md) (entries 7, 8 and 12), [study 14](../research/studies/14-compiling-fast.md); otmof-ops/cig-script `docs/research/luajit.md`, entry B7
- Related: [0005](0005-what-goes-native-first.md) (typed specializations), [0006](0006-native-code-in-a-program.md) (the section, the loader, leaving), [0007](0007-where-the-pieces-live.md) (crates)

## The question

[0005](0005-what-goes-native-first.md) compiled the functions whose every value is a number, and left the rest for later steps: loops at the top level, lists and maps through calls into the runtime, integer division through exits to the VM, and dynamic values once the value layout is decided. Its first step ran, and its numbers hold: a function it covers takes 0.045 to 0.128 of its stage `b` time ([BENCHMARKS-2026-11-23-stage-c](../BENCHMARKS-2026-11-23-stage-c.md)). **What does the rest of a program run as, and in what order does it get there?**

## What was measured and read

- **Numbers alone are rare.** Of the 21 programs of the shared benchmark set that have a hot loop, three compute on numbers alone (`fib`, `loop`, `mandel`). The other 18 index a list, read a field, call a method, build a string or call a closure inside the loop. Of cigo's 1,038 functions, the first step compiles none.
- **Most hot loops are at the top level,** outside any function, so nothing calls them: the unit of 0005 (a function and a row of argument types, entered at a call) does not reach them.
- **A unit that cannot hold a list cannot hold the loop around it.** One `xs[i]` in a loop of arithmetic keeps the whole loop on the bytecode. Each of 0005's later steps would have needed its own way in and out of native code for the same loop.
- **Every production engine keeps its lower tier under its native code and goes back to it at an exact instruction,** with the lower tier's state rebuilt ([study 04](../research/studies/04-spidermonkey-cacheir-and-warp.md), entries 9 and 17; [study 12](../research/studies/12-v8-and-javascriptcore-tiers.md), entries 8 and 11; LuaJIT's snapshots, entry B7). cig-cherry needs the same exit (#32's second comment).
- **cig's VM keeps a frame's whole state in one place:** its registers, in one stack of values, with the open tries and burns beside it. Nothing of a running function lives anywhere else.

## The decision

### 1. A function's native code is a body, and it runs on the frame the VM made

- **A body** is the native code of one function of the module, the top level included. It is entered with the frame the VM pushed for the call: the same registers, in the same place, holding the same values the bytecode would find.
- **Native code keeps no state of its own that the bytecode needs.** Between two instructions, whatever the bytecode would read is either in the frame or is written there before anything else can read it (section 5).
- So a stage `c` program is still a stage `b` program with native code added ([0005](0005-what-goes-native-first.md), point 1), and a function's body and its bytecode are two ways to run the same frame.

### 2. A body can stop at any instruction, and the bytecode goes on from there

- **A body returns to the VM with a pc:** "go on here". The VM's loop runs the bytecode from that instruction, as it would have had it run the function from the start.
- **That is the only way a body leaves,** and it is used for everything native code does not do:
  - **an error.** Native code never makes one ([0006](0006-native-code-in-a-program.md), section 5). Where an operation cannot give a result, the body leaves at that instruction and the interpreter runs it and raises: the code, the message, the hint and the position are the interpreter's because the interpreter made them. No table of sites and no operands are handed over.
  - **the step budget.** A step mark that would overspend the budget is not counted by native code: the body leaves at the mark, and the interpreter counts it and raises `E515`.
  - **a call, a tail call, a return.** The VM's own instruction makes the frame, checks the arity and the depth (`E401`, `E506`, `E514`), and ends the frame. A body goes on after a call when the callee has returned.
  - **anything a body has no code for.**
- **A body can be entered where it can be gone on from:** at the function's start, after each call, at the start of each loop, and at each `catch` and `finally`. These are its **resume points**. When the bytecode reaches one in a function that has a body, the VM enters the body there.
- **Nothing depends on a body being used.** A run that enters no body is a stage `b` run. `CIG_NATIVE=0` and every case where the section cannot be loaded ([0006](0006-native-code-in-a-program.md), section 3) stay what they are.

### 3. What is not inline yet, the interpreter runs

- **The context carries a table of functions of the runtime** ([0006](0006-native-code-in-a-program.md), section 2: "calls go through a table reached from the context, never through a symbol"). It starts with one: **run** the bytecode from this pc while it stays inside this range of instructions, and say where it stopped.
- **A stretch of instructions with no native form is one such call,** and what runs is the interpreter's own code for them, at the interpreter's own speed. An instruction inside the stretch that raises is offered to the frame's tries as it is at stage `b`; the body is told, and returns.
- **So every construct of the language is in every body from the first one built:** burns and their compensations, hops, chains, `try`, closures and captured variables, builtins and methods are the VM's instructions, run by the VM, in order, through the one kernel. Nothing is moved across a burn because nothing of a burn is compiled.
- **An instruction moves from the interpreter to native code when its inline form is ready,** one kind at a time, and each move is held to the tree-walker by the differential suite before it merges.

### 4. An inline form is the interpreter's result for the operands it tests for

- **Native code reads a register's type from the value itself** (a tag) and takes its fast path only for the types the path was written for: two ints, two floats, an int and a float, a bool. For anything else it runs that one instruction through the interpreter (section 3).
- **A fast path gives exactly what the interpreter gives** for those operands, or it is not taken: an int sum that overflows, a zero divisor, a NaN in an ordering, an index past a list's end all go to the interpreter, which raises.
- **Writing a register never loses a value that has to be freed.** A fast path writes a number over a number; a register holding anything else is written by the interpreter.
- **A captured variable's register is never touched inline.** It carries a cell the closures share; the interpreter's instructions read and write it.

### 5. Stage D on the frame: a register of proven type lives in a machine register

- **A type pass over the bytecode** gives, for each register at each instruction, the type it has on every path the bytecode can take: `int`, `float`, `bool`, `null`, or "anything". It is the lattice of [0005](0005-what-goes-native-first.md) and #34, read from the instructions' own rules (an `int` plus an `int` is an `int` or an error; a counted loop's variable is an `int`).
- **A register proven to be a number or a bool is held in a machine register** while native code runs: no tag is tested, nothing is read from or written to the frame, and a loop of arithmetic is a loop of machine arithmetic.
- **It is written back to the frame before anything else can read it:** before the interpreter runs a stretch, before the body leaves, and where two paths meet that do not agree on it. (Where somebody reads it again and the frame does not have it: "What is stored, and when", below.)
- **Proven, never guessed.** #34 keeps speculation (types that a profile or the VM saw) apart from inference, and so does this: a body tests no guess. What is not proven is read with its tag (section 4).
- **A proven type is still checked where it comes from the frame** (at a resume point, after a stretch the interpreter ran): one compare a register. A value of another type there is a defect in the type pass, and the run stops with an internal error naming the place: never a wrong answer ([0006](0006-native-code-in-a-program.md), section 5).
- **A function with a `try` keeps every register in the frame** for now. A `catch` or a `finally` can be entered from any instruction of its range, and the type pass does not yet follow that. (Since 2026-12-30 it does, and only what the catch reads has to be in the frame: [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 8.)

  **Amended 2026-12-30: the `try` itself is no instruction** (cig-script's decision 0038, interface 16). The VM kept a record of each `try` a frame was in, so a body had the interpreter open and close them, and a loop with one in each turn wasn't worth machine code. Now the VM finds the handler by the pc an error was raised at. That holds for a function it calls quiet, which is nearly every one: no `try` of it has a burn inside, and only errors come into a `finally`. There a body leaves `try.enter` and `try.leave` out, and the plan weighs them as nothing. Whether a function is quiet isn't decided here. The compiler asks what the VM asks (`cig_bytecode::Quiet::of`), of the function as the module has it: if the two disagreed, an error would go past its handler.

  **And a `finally` is written out** (the same decision, section 6). Each way out of such a `try` is plain code with a copy of the block in it, so a function with a `finally` is quiet as well. Only an error comes into the block at the handler's place, and it's a way in like a catch. The `try.leave` at its end raises that error again. A body ends there, as it does at a `throw`, and the interpreter raises it. What keeps records still is a function with a burn in a `try`, or with a `finally` that is long or has a function in it. Another `finally` in the same function may be written out all the same, and nobody goes on from that one's end either (`Flow::only_raises`). The flow had a way from there to whatever stands behind it, which reads what nobody has on that way, and so the function had no body made from a picture.

  **How the plan weighs a `cough`:** as the end of the way that it stands on, for nothing. So it does a call of a function that only coughs (it has no `ret`). Where each turn of a loop ends so, the loop stays the interpreter's: a body would be left and entered again in each turn.

### 6. What native code knows of a value

- **Four things, and they are part of the interface version:** a value's size in a frame, where its tag is, where its number is, and the tags of null, bool, int and float. `cig-native` states them; the runtime checks them against its value type when it is built.
- **The value type gets a stated representation** (a tag byte, then the payload), which Rust otherwise leaves to the compiler. Its size does not change.
- **This decides nothing of #35.** A new layout changes those constants and the interface number, and every program is rebuilt, as for any change of interface. Strings, lists, maps and functions stay behind the runtime's own functions: native code never reads inside one, with one exception stated when it is built (a list's elements, through a view the runtime gives and takes back).

### 7. Calls

- **A call from a body goes through the VM,** which does what it does at stage `b` and then enters the callee's body, its typed entry ([0005](0005-what-goes-native-first.md)), or its bytecode. The caller's body resumes at the pc after the call.
- **Typed entries stay.** A function on numbers alone keeps the entry of 0005: its arguments in registers, no frame, a direct call from one entry to another. It is the fast call, and the VM's guard at a call still chooses it first.
- **A direct call from a body to a typed entry,** where the type pass proves the arguments' types and the lowering names the callee, is a later step of this record. So is a call from one body to another without the VM.

### 8. What stays exact, and by what

| | how |
|---|---|
| errors: code, message, hint, position | the interpreter raises every one, at the instruction, from the frame |
| the step budget | native code counts a mark's steps only when the budget holds all of them; otherwise the interpreter counts them one by one |
| what a loop says when the budget ends inside it | the frame's loop nesting is written with every mark, as the bytecode's `steps` writes it |
| the call depth, the stack's ceiling, the arity | the VM's call |
| burns, the journal, rollback | the VM's instructions, in order, through the one kernel |
| `try`, `catch`, `finally` | the VM's handler tables, entered at the instruction that raised |
| the order of output | `exhale` is the VM's instruction |
| floats | the same operations in the same order, no contraction, no reassociation ([0005](0005-what-goes-native-first.md), point 6) |

### 9. Which functions get a body

- **The build chooses, by a rule that reads only the program,** so the same input gives the same bytes: a function gets a body when native code has something to add to it. The first rule is "it has a loop"; it is tuned by measurement and each change of rule is a change of the generator's version.
- **The rule a section was built with is written in the section,** so `cigcompile verify` compiles with the same one. The differential suite builds every case with a body for every function as well.

### 10. The section and the context ([0006](0006-native-code-in-a-program.md)) grow

- **The section's version is 2.** After the entry and site tables come a **body table** (the function, where its code starts, its resume points) and a **resume table** (the pc of each). A reader refuses a body for a function the module does not have, a resume point that is not the start of an instruction, and tables out of order, as it refuses a bad entry.
- **The interface version is 2.** The context gains the frame's address, the table of runtime functions, the frame's loop nesting, and a word the runtime's functions are handed back. A body's signature is `(context, resume point) -> where it stopped`.
- **Loading.** A program whose top level has a body reads and maps its section when the run starts, not at the first call. A program without one is unchanged.
- **Who answers for the bytes is unchanged** ([0006](0006-native-code-in-a-program.md), section 3). Native code now writes the VM's registers, which is no more than it could do before: it is machine code in the program's own process, trusted as the runtime is, and `cigcompile verify` holds it to the compiler byte for byte.

## Why this, and not 0005's later steps one by one

- **One way in and one way out.** Loops at the top level, lists and maps, integer division and dynamic values each needed a path between native code and the VM. Leaving at a pc with the frame whole is that path for all of them, and it is the exit cig-cherry needs.
- **It lands in steps, and every step is correct.** 0005 held the generic path back because a program had to compile every construct before the first one shipped. With the interpreter under every body, the first body built already runs every construct; what changes from step to step is only how much of it is machine code.
- **The three things the generic path waited for are not needed for it:**
  - *the value layout* (#35): native code knows a number's tag and place, and nothing else of a value (section 6);
  - *a runtime library with a C interface* (#4): the table in the context, which starts with one function;
  - *a linker* in the compiler: the code stays in the `native` section, mapped as it is ([0006](0006-native-code-in-a-program.md)).
- **It is where the numbers are.** Field reads, list indexing and calls through the runtime gain little over a good interpreter; what gains is arithmetic and control on values whose type is known, and that is now reachable inside any loop, not only in functions made of nothing else.

## What it costs

- **A round trip.** Entering a body and leaving it costs more than the interpreter's own dispatch of one instruction. A function made of calls and nothing else gains nothing from a body, which is what the rule of section 9 is for.
- **Code size.** A body is larger than its bytecode. The build reports it.
- **Start.** A program with a body for its top level reads, checks and maps its native section before its first statement.
- **Two generators' worth of rules to keep exact:** the typed entries of 0005 and the bodies of this record. They share the back end, the section, the loader and the suite.

## What is not decided here

- Speculation: types from a profile or from what the VM saw, with exits that give up a guess (#33, #34, otmof-ops/cig-script#256). The exit this record builds is the one they need.
- Shapes for maps and typed storage for lists (#35). Until then a field read and a method call are the interpreter's.
- Inlining a small function into its caller (#33).
- Native code on macOS and Windows: [0006](0006-native-code-in-a-program.md), section 3, still holds.

## What would change it

- **A body that makes its function slower.** Each step is measured on the shared set against stage `b`; a program that loses is fixed by the rule of section 9 or by the step being held back, and the figure is published either way.
- **A difference from the tree-walker** that the differential suite can show, in any program, at any step. There is no acceptable number of those.
- **The round trip's cost,** if measurement shows calls dominate what is left: then a call from body to body without the VM moves up the order.

## What the first bodies showed, and what changed

The first build made a body for every function with a loop, with every instruction that has an inline form native and every resume point of section 2. It was right on all 25 programs of the shared set at its first full run, in every mode, and **14 of the 25 were slower than their stage `b` programs**, by up to 2.04 times. Three causes, and what each changed:

- **Between two resume points the VM ran a function with a body one instruction at a time,** on its general path. It now runs it on its fast loop, as a function without a body: a second copy of that loop, on the machine that has bodies, so a program without them runs the code it ran before (stage `b`'s instruction counts moved by under 0.1%). That alone took `fannkuch` from 1.85 to 1.08 and `richards` from 2.04 to 1.19.
- **Crossing between native code and the interpreter costs several instructions' worth, and a loop of mixed work crosses at every other instruction.** A stretch is about 12 ns here, leaving a body and entering it again about 30 ns, and an instruction saves about 2 ns by being native. So "it has a loop" (section 9) is not when native code has something to add. **Section 9's rule is now a plan:** each loop, innermost first, is settled by what its own instructions cost a turn as native code, as stretches or left to the VM, the cheapest answers found exactly, with "all of it is the interpreter's" always among them. A function none of whose loops pays gets no body. The plan and its figures are in the generator's [README](../../crates/cig-codegen/README.md); the differential suite still builds every case with a body for every function, now as two more programs a script (one with every proven type checked).
- **Section 2's resume points are the compiler's to choose,** and a body lists only the ones its native code starts at: the start of a native loop, the instruction after a call inside one. The VM stops its fast loop before each and enters there. A body need not be entered at its function's start, and the section no longer asks for it.

**A test of an operand's tag is a guess, and it is counted.** Section 5 stands for a held register: proven, never guessed. An inline form on a register of unknown type (section 4) tests the tag and has the interpreter run the instruction when the test fails, and that failure is a call, where the interpreter alone would have spent 2 ns. So:

- **the plan counts such a form as failing a share of the time,** and lets it join a stretch beside it, where failing costs nothing;
- **the runtime counts the failures** (a third function of its table, `again`, runs the one instruction) and **gives a body up** at the resume point it was entered at when more than one in 16 steps fails over 64 failures. The bytecode then has the loop. What a wrong guess can cost is bounded at a few microseconds a loop.

**The checked build earned its place on its first full run.** The suite's second test build compares every type the pass proved with the register's real tag (section 5's check, at every instruction instead of where a value comes from the frame). Of 3,038 rows, 6 differed, on three of the hundred random programs, and the pass was wrong: a range written as a value is checked by a `forprep` whose jump goes to the very next instruction, the pass kept the rule of the path that writes the loop's variable, and so took that register for an int after an empty range that leaves it alone. Where an instruction's two ways on reach the same pc, a register now has a type only when both give it. No program built by the rule a build uses differed, and none would have computed wrongly (a held register is checked where it is read from the frame, and the run stops); the run would have stopped with an internal error on a script that was right.

This is the exit that speculation needs ("What is not decided here"), built small: a guess that fails goes back to the interpreter at an exact instruction, and one that keeps failing is given up.

**With the plan, no program of the 25 is slower than its stage `b` program** (0.91 to 1.05 of its time, whole processes, start-up included), and `fib`, `loop` and `mandel` take 0.13, 0.28 and 0.14 of it. The other programs' loops are left to the bytecode: what they need is in "What is not decided here" (lists, fields) and section 7 (calls), and the plan will take each loop native the day its instructions have inline forms that pay.

**The first such forms: a list's elements, by an int.** Decided here because it did not need #35: native code does not learn what a list is. It asks the runtime where a list's elements lie and how many there are (the function `list` of the runtime's table, which 0006's interface 2 already had), keeps the answer in two machine registers, and reads and writes elements that own no memory (numbers, bools, null) there. The answer holds until native code next calls a function of the runtime that runs the interpreter, after which it asks again; a loop that is native whole asks once. The plan carries that as a fourth state of the ring (the loop's lists are in view). With it `fannkuch` takes 0.27 of its stage `b` time, `sieve` 0.75, `deltablue` 0.90 and `richards` 0.93.

**Measured as published, 2026-11-24** ([the paper](https://github.com/otmof-ops/cig-script/blob/main/docs/BENCHMARKS-2026-11-24.md): both built from `main`, cig as a release is built, two passes of 21 rounds pinned to one core, every number computed twice). Stage `c` over stage `b`: 0.52 at the geometric mean of the 8 programs with native code (`mandel` 0.18, `fib` 0.26, `fannkuch` 0.30, `loop` 0.50, `sieve` 0.78, `deltablue` 0.92), and 0.78 over all 21 compute programs, faster on 7, level on 14, slower on none. Against the other languages over those 21: 0.66 of CPython 3.12's time, 1.37 times Lua 5.4's, 2.54 times LuaJIT's. The figures before this paragraph are first readings from the changes that made them, on a build for the same machine's own C library; these are the ones to quote.

## A call from a body, and a function's own code

Section 7 had a call go through the VM: the body returned at it, the VM's loop made it, and the body was entered again after it. The plan then showed the price, about 30 ns a call on top of the call itself: no loop that calls could stay native, and 14 of the 21 programs stayed level with stage `b`. Four things changed (2026-11-25).

- **The runtime carries a call.** `run`, the function a body hands a stretch of instructions to, now makes a call it finds there and runs the callee to its return before it goes on. It is the VM's own loop, started once more on the frames above the body's, and it enters the callee's body where it has one. An error is offered to those frames first, as the VM's loop offers it, and one that none of them takes is raised at the call in the body's frame, where stage `b` raises it. The depth limit, the step budget and the stack's ceiling fall where they fell, because the instructions that count them are the same ones. Where the stack has no room for the loop once more, `run` stops at the call as it did. The interface did not change: a body built before this runs as it ran.
- **A call is weighed.** In the plan a call is either left to the VM's loop (the body's way out and its way in again) or part of a stretch (the stretch, which the instruction that loads the callee usually shares, and a little more). A loop with enough arithmetic around a call stays native around it.
- **A function's straight code is weighed too,** as a line from its call to its return, the loops in it as items. Entering a body at its function's first instruction is the cheap way in, about a quarter of entering one anywhere else: the frame is new, no register is held in a machine register yet, and nothing is read back. So a small function of arithmetic that a hot loop calls gets a body, and the call that reaches it is carried. The top level runs once, and only its loops are weighed.
- **An int divided by an int is inline:** an int when it divides exactly, the two as floats otherwise, which is the interpreter's rule. It had kept `spectral`'s kernel off machine code.

**What measuring found in the runtime itself,** each fixed where it was:

- **The VM's own call was slow in two places,** at every stage. A new frame's registers were set to null through two calls a register, and the fast loop asked its second tier about every `call` and `ret`. With both fixed a stage `b` program runs `fib` in 12.7% fewer instructions, `spectral` and `trees` in 9.7% fewer.
- **A function with a body paid for it at every instruction the interpreter ran.** Between two resume points the VM tested each instruction it went on to against the body's resume points. A plan that gave `nbody`'s functions a body for their first lines alone made the whole program 4% slower. The VM now reads a table of the function's instructions that has none where a resume point is, and stops there by itself: a function with a body runs the rest of its bytecode at the speed of one without.
- **One guess that always fails takes its whole loop with it.** With a lower figure for a stretch, one `mov` of a list (what `perm1.slice(0)` returned) moved into `fannkuch`'s native loop. It failed once a turn, the turns of the first permutations are short, and the runtime gave the loop up inside its first 64 turns: 0.23 of stage `b` became 0.96. So the figures for a stretch and for a list's view stay where the whole set holds, and a guess is still counted, at four tenths of its call (giving up bounds the rest). An answer for one guess rather than for the loop around it needs code the runtime can replace, or a profile; it is with speculation in "What is not decided here".

**First readings** (this machine, cig built for its own C library, cycles of whole processes pinned to one core): `spectral` takes 0.79 of its stage `b` time, where it took 1.02, and 0.65 with a body for every function; no other program of the set moved by more than 3% against the plan before; and stage `b` itself takes 0.89 of its time on `fib` and 0.95 on `trees`.

**What this is not** is a call from native code to native code with no runtime between them. The callee still gets its frame from the VM's `call`, which costs about what it cost, so a loop whose work is a call of a small function gains what its arithmetic gains and no more. The next step runs a known small callee's instructions on the caller's own registers (a callee's frame starts at the caller's `R(A+1)`, so they are the same registers) and makes the callee's frame only where the interpreter is needed.

**Amended with `callf` (2026-12-22, otmof-ops/cig-script#339).** Three statements above are no longer all of it, for a call of a `pull` that captures nothing, which the bytecode now writes as `callf A, B, K` (the callee by its index, no function value read):

- **Section 2's "a call ... checks the arity and the depth".** At a `callf` the arity is checked when the function is verified (`callee-arity-mismatch`), not at the call; the depth and the stack's ceiling are still the call's (`E506`, `E514`). The pc after a `callf` is a resume point as the pc after a `call` is.
- **Section 7's "where ... the lowering names the callee".** It does now: the callee of a `callf` is known when the body is compiled, always a `pull` with no upvalue and the right number of parameters. The direct call from a body to a typed entry, and the call from body to body without the VM, need no guess of the callee there. Neither is built; a `callf` still goes through the VM, left or carried.
- **"A call is weighed": "the stretch, which the instruction that loads the callee usually shares".** A `callf` has no such instruction. Its stretch is the call alone unless a neighbor is the interpreter's too, and the ring of its loop has one item fewer. Carried, a `callf` is weighed at a figure of its own (`carry_index`, 0, where a `call`'s `carry` is 40): counted with the kit of `docs/research/data/plan-costs`, it costs no more than the stretch it is in, and the same call through a function value costs 64 units more.

And one rule is new with it: **the generator has an answer for every opcode in one list, and declines a function that holds an instruction it has none for** (`ops::answer` in `cig-codegen`; the function gets no body and its reason names the instruction). Before, an opcode the bytecode gained fell through each pass's fallback and was compiled as an instruction that does nothing special, with no resume point after it and no register forgotten.

## What owns memory is asked for, and a loop over a list

The section above ends on a limit: one guess that always fails takes its loop with it. The commonest such guess was not about a script's values at all. A `mov` of a list, or a number written over a register that still held a string from an earlier turn, is something machine code cannot do (the count such a value is shared and freed by is the runtime's), so the body had the interpreter run the instruction, and the runtime counted a failed guess (2026-11-25).

- **The runtime's table gains three functions** (cig-native, interface 2). `copy(dst, src)` is `mov` for a value that owns memory, or over one. `clear(reg)` frees what a register holds before a number is stored there. `push(list, value, dst)` is a list's own `push`. None runs an instruction, and none is a failed guess.
- **A register is cleared only where its instruction can no longer fail:** after every operand is tested and read, just before the store. An instruction the interpreter runs instead has to find the register as it was (it may read it, and it may raise and leave it).
- **`for x in xs` is native** where the items are numbers, bools or null: the loop's list is read where it lies, as an index reads one. Whether a loop's items own memory is read from the loop itself. An item that is the object of a field or an index, or the receiver of a method, does, and such a loop's `iternext` stays the interpreter's.
- **`xs.push(v)` is native,** through `push`.

**First readings** (as above): `fannkuch` no longer depends on where one `mov` falls, and takes 0.23 of its stage `b` time under every set of figures tried. `sieve`, whose list is built by `push` and counted by a `for`, takes 0.39 of it, where it took 0.71. The test build with a body for every function, which pays for every crossing, went from 0.76 of stage `b` at the geometric mean of the 21 programs to 0.69.

**What the figures still cannot do** is tell two loops apart that the same numbers describe. With a stretch at 70 instead of 120, `spectral`'s inner loop goes native around its call and the program takes 0.70; `nbody`'s loops, whose arithmetic sits between field reads, go native in pieces and the program takes 1.05. The figures stay where no program loses. What separates the two is what a stretch costs each: how many registers are written to the frame and read back around it, and how much of the work between two stretches is on registers the pass could not type. That is the plan's next refinement, and inlining the callee removes `spectral`'s stretch altogether.

## A map's field, and the runtime for one instruction

Two limits were left standing. A loop that reads a record's fields stayed bytecode (`nbody`, level with stage `b`), because a field read was a hash and a key compare only the interpreter did. And anything machine code had no form for cost a stretch, about 12 ns, or a failed guess, which is counted against the body.

- **cig's runtime gives a map a shape.** Every map a script writes as a record has a number that every map has which got the same keys in the same order; maps of one shape have the same keys in the same places. The runtime keeps, for each field instruction, the shape of the last map it found the field in and the field's place there, in a cell a body can read (`ctx.sites`). It is a second layer over the entries, which are what they were: a map without a shape is looked up as before, and nothing a script can see changes.
- **A field is one compare and a load.** The runtime's table gains `fields(reg)`: where a map's values lie, how far each is from the last, and its shape, held as a view like a list's. A `getfield` compares the shape with the one in its cell and copies the value at the cell's place; a `setfield` stores there. Both take a value that owns no memory. A map of another shape, of none, or a field that holds a string is the runtime's. (Since cig-native's interface 3, 2026-12-23, the cell has how far the value lies from the map's first, where it had the place, and `fields` says the shape and the first value's address and no step: a map's values may lie as far apart as the runtime likes, and nothing is multiplied at an access.)
- **`quick(pc)` is the runtime for one instruction.** It runs the instruction at `pc` where the frame stands, without the interpreter's loop: 1 when it ran, 0 when it did nothing, 2 when it raised. It never runs what jumps, counts a step or ends the frame. Two uses. The fall back of every form that tests its operands asks it before the interpreter, so a string where a number was guessed is a call, not a failed guess. And an instruction with no form at all (an upvalue, a string, a list or a map made, a builtin that calls no function of the script) is one such call, which the plan weighs against a stretch.
- **`elem(dst, list, index)`** puts an item that owns memory in its register, so `for x in xs` is native whatever the items are. `iternext` keeps the loop's place in the loop's own registers, so it is the body's instruction, never `quick`'s.
- **`math.sqrt`** of a number not below zero is a machine instruction: the one builtin with a form of its own.
- **`type_of(x) == "int"`** is a compare of the tag of `x` (since 2026-12-26; decision 0022, section 5): the `callb` of `type_of` is not made where its text is read by the one comparison behind it and by nothing else, and the comparison reads no text.

**The section above ends on a limit this removes.** One guess that always fails no longer takes its loop with it, whatever the guess is about: its fall back is the runtime's fast path, which is not counted. `copy` and `clear` are what that looked like for two cases; `quick` is the general answer. What is still counted is what neither machine code nor the runtime's fast path runs, which is the interpreter's general path: an error, a call, a `burn`.

**What measuring found in the runtime,** each fixed where it was:

- **A value moved as one block stalls.** A value written a field at a time and then read back sixteen bytes at once cannot be forwarded from the stores, and the processor waits about fifteen cycles for them. It was over half of a `quick` call as first written, and it sat in the VM's second tier wherever a builtin's result or a built string went to its register. Both store the tag and the payload as they were written.
- **A call carried under a body had become the slow one.** The interpreter's own calls now switch frames beside its fast loop; a carried call still went through the general path. It is made the same way now, and its return comes back to the body's frame without it.
- **The plan's figures were of the runtime before.** With the fast loop reading each instruction's own word and calls no longer leaving it, the interpreter runs the 21 programs in 0.85 of the time it took. A plan made with the old figure (an instruction in the interpreter at 21) gave bodies to functions the bytecode now runs faster: `trees`, whose work is calls, took 0.85 of the old stage `b` time compiled and 0.77 as bytecode. The figures were fit again by sweeps: an instruction in the interpreter 15, a list's element there 30, a field 24, and a loop taken to make ten turns.

**First readings** (this machine, cig built for its own C library, cycles of whole processes pinned to one core, against the stage `b` program on the runtime before this run): `nbody` takes 0.43 of that time, where it took 1.01; `richards` 0.65, where it took 0.94; `sieve` 0.37 and `fannkuch` 0.21, as before. Over the 21 programs stage `c` takes 0.585 (it took 0.667 before the list forms and 0.639 after them), and 0.602 with a body for every function. The bytecode alone takes 0.847 on the new runtime, so against today's stage `b` the compiled programs take 0.70; none takes more than 1.04 of its bytecode, which is the measurement's noise on the string programs.

**What this is not** is a type for what a field holds. A value read from a field is of unknown type, so every `+` on it tests its operands and every result goes back to the frame: about fifteen machine instructions where a proven float takes one. `nbody` spends most of its stage `c` time in its own machine code for that reason. The next step is the one decision 0005 named stage `d`'s: take a field's type from what the site has seen, guard it at the read, and leave the body where the guard fails.

## A loop's scratch registers

A benchmark run the day after the list forms showed what one of them cost where it was not needed. `mandel`, whose loops are floats and nothing else, ran 6.7% more machine instructions than before `clear` existed, and 11% more cycles; `loop` 2.9% and 8.5%.

- **The cause was a call nobody makes.** An inline write over a register whose old value is not proven tests that value first: one that owns memory is the runtime's to free (`clear`), and then the write goes on. A temporary of a loop is never proven at its first write, since on the way into the loop it holds whatever was left there. So each write of each turn carried the test, and beside it the call. The call never runs in a loop of numbers, and it does not have to: every float the loop held in a machine register had to be kept in memory around it, because a call does not preserve them. Laying the call's block out away from the loop changed nothing; without the test and the call `mandel` ran 35% fewer cycles.
- **A register nobody reads again holds nothing anyone can see.** `src/live.rs` computes, from the bytecode's own flow, which registers are read again before they are written. One that is not, where a loop starts, can be freed there: its value is gone at its next write in any case.
- **Some instructions only ever write numbers.** `a - b`, `a / b`, `a % b`, a negation, a comparison and `not` give a number or a bool, or raise, whatever their operands are and whoever runs them. `a + b` joins two strings and two lists, so it counts when one operand is proven to be neither; `a * b` repeats a string by an int, so it counts when one operand is a float or both are proven numbers. A number loaded, a copy of a proven number and a counted loop's own registers count; a field, an element, a call's result and a string do not.
- **Together that is a loop's scratch registers:** dead where the loop starts, written in the loop only by such instructions, with no cell and no call that leaves them undefined, in a loop whose first instruction is its one way in. Such a register owns no memory anywhere in the loop once it has been freed at the entry, so every write to it is a plain store, and it can live in a machine register through the whole loop.
- **Where they are freed.** The loop's first block is its entry from outside: it tests each scratch register and has the runtime free the ones that own memory. A turn of the loop jumps to the head past that block. A register an outer loop has as its own was made ready there.
- **Two other ways in.** A body can be entered at a resume point inside the loop, after the interpreter started the loop; and the interpreter can come back into the loop from a stretch that began before it. Both make the loop's registers ready before native code goes on: one nobody reads again is freed; one that is read again was written in this turn by an instruction that only writes numbers, so it is tested, and a value that owns memory there is a defect, as a register that is not of its proven type is.
- **Where none is taken.** A function with a handler or a burn has none (an error and a compensation go to code this pass does not follow), and a loop that can be entered past its first instruction has none.
- **The checked build tests every such write** instead of trusting it, so the differential suite runs the rule on every loop of every script.

**Measured** (cycles of whole processes, pinned to one core, against this compiler before, on one runtime): `mandel` 0.66, `loop` 0.90, `fannkuch` 0.98, `richards` 0.98, and the 21 programs 0.976; instructions `mandel` 0.71 and `loop` 0.79, none more than 1.001.

**What it leaves.** `nbody` barely moves (0.99): its temporaries are written by `+` and `*` on values read from fields, which may be strings for all the pass knows. That is the same missing fact as before, a type for what a field holds; with it those writes are plain too. A `mov` of a value that is not proven still carries its own call (`copy`), for the same reason and with the same cost to the loop around it.

## What is stored, and when

A held register is in the frame before anything else can read the frame (section 5). Until 2026-12-23 that was every held register, written at every such place. What it cost showed when the type pass learned what a few builtins give. `stick scale = int(args.get(0, "1"))`, the first line of many programs, then put an int in a machine register for the whole run, and each question the body asked the runtime stored it once more: `richards` went from 0.987 of its bytecode's instructions to 1.010, for knowing more.

- **What nobody reads again is not stored.** A register that every way from here writes before it reads it (`src/live.rs`) stays in its machine register, and its place keeps an older value, which owns no memory and which nothing reads. A loop's turn no longer stores, on its way back to the loop's head, what it computed on the way. Decision [0010](0010-guesses-in-the-generator.md) (section 4) had this for a body that holds a guess; it is every body's now.
- **What the frame has already is not stored again.** `src/unstored.rs` is a forward pass over the bytecode's flow. It says, for each instruction, which held registers may be in a machine register alone: the ones machine code has written since the last place that stored them. Where the runtime was asked, where the interpreter ran and where the body was entered, none is. Where two ways meet, one that either left unstored is unstored.
- **A loop's limit is stored on the way in.** A turn is one piece of code for the first turn and for every other. A register the loop only reads, and that came to it unstored, would be stored by each turn's first question. So where every turn asks the runtime something, such registers are stored on the way into the loop. A loop that asks on some turns only stores nothing ahead: it may never ask.
- **One list of what asks.** Whether an instruction's form asks the runtime on every way through it is one function's answer (`asks` in `body.rs`), which the emitter goes by and the pass reads. A form that asks only where its operands are not what it covers stores on that way alone.
- **A build that looks.** A store that is wrongly left out leaves an old number in the frame, and a program shows that only if something reads it. `CIGCOMPILE_BODIES=every-audited` builds the same bodies with a compare at each place a store is left out, and stops with `Defect(pc)` where the frame has another value. `DIFF_AUDIT=1` makes the suite's test builds so, and CI runs them so on every script.

**Measured** 2026-12-23: the 25 programs of cig-script's `bench/compute` under `cig run`, each with the native code `cig cherry warm` makes from the profile four of its own runs kept, by the generator before this section and after it, on one cig. User instructions, over those of the program's bytecode; the least of four runs.

| program | before | after | after ÷ before |
|---|---:|---:|---:|
| `mandel` | 0.108 | 0.088 | 0.811 |
| `loop` | 0.237 | 0.214 | 0.904 |
| `richards` | 1.010 | 0.934 | 0.926 |
| `nbody` | 0.383 | 0.361 | 0.941 |
| `sieve` | 0.360 | 0.342 | 0.949 |
| `fannkuch` | 0.296 | 0.285 | 0.962 |
| `strings` | 0.912 | 0.885 | 0.970 |
| `deltablue` | 0.406 | 0.395 | 0.974 |
| `regex-ish` | 0.951 | 0.926 | 0.974 |
| `lists` | 0.927 | 0.919 | 0.992 |
| `csv` | 0.992 | 0.986 | 0.994 |
| `words` | 0.958 | 0.953 | 0.995 |

The other 13 are within 0.07% of what they were. Over the 25 the geometric mean goes from 0.657 to 0.640.

**What it leaves.** Where a loop asks on some turns only, its limit is stored at each question.

## Typed entries the plan leaves out, and a body nothing enters

Until 2026-12-23 every specialization that qualified got a typed entry ([0005](0005-what-goes-native-first.md)), and a function could have an entry and a body. Counted on 2026-12-22 (`docs/research/data/plan-costs`, "Measured on 2026-12-23"), both cost where they do not pay.

- **A call from the VM's loop into a typed entry costs more than the same call interpreted,** for a short callee: 247 machine instructions a call more for `pull one(n) { snuff n }`. The cost is the VM's side of the call (it finds the entry's row, reads the arguments, writes the result) and not the entry, which is 29 instructions. Over five straight callees the difference is 309.5 less 36.8 for each bytecode instruction of the callee, level at 8.4 instructions: in the plan's units, 113 less 13 an instruction (`entry` and `entry_instr` in `COSTS`).
- **So under the plan's rule a specialization gets no typed entry when all of these hold** (`unpaying` in `qualify.rs`): one call of it runs 8 instructions or fewer (`13 x I <= 113`); nothing compiled calls it, itself included; and it calls nothing compiled. `I` is the function's length in bytecode instructions, with a loop's instructions counted as many times as a loop is taken to turn (`turns`), so no function with a loop is left out. A call from machine code into an entry is a machine call and pays at any length (three self calls of a 12-instruction function are 1,752 instructions ahead of the bytecode), so a short function that something compiled calls keeps its entry.
- **A function whose every call in the module goes to its typed entry gets no body** (`entered` in `qualify.rs`). Such a body is entered by nothing: it costs 43 instructions a call beside the entry, and its bytes are loaded at every start. "Every call" is read from the IR: nothing reads the function as a value (its declaration's closure has one use, the slot it is declared into, and that slot is never loaded or stored), it is called at least once, and each call of it, in every specialization of the function the call is in, enters a specialization that is compiled. A call in code the inference did not reach counts as a call that enters none. **Since 2026-12-24 one kind of function is excepted** (`--running`): a script asks for its code while it runs, and a function it has a frame of then gets a body beside its entry, with a way in at every loop's head. That frame makes no call any more, and with the entry alone it stayed on its bytecode to the loop's end: 628 ms for a loop that takes 213 with the way in, and 204 with its code from the start.
- **Both are the plan's rule's.** Under `--rule every`, which the tests build with, everything that qualifies is compiled and every function gets a body, so every form and every way in still runs. `compile`, which has the IR alone, compiles every specialization that qualifies.
- **Each says so in the report:** `one call of it runs 2 instructions and nothing compiled calls it: the call into a typed entry costs more than the entry saves under 9`, and `every call of it in the module goes to its typed entry, so it gets no body`.
- **The suite holds both sides.** Its typed corpus keeps its small programs, which get no entry under the plan's rule and every entry under `--rule every`, and has 21 more whose functions pay (`tests/corpus/typed/long-*` and `called-*`: the same edges, in functions of 10 to 25 instructions or in small functions a compiled one calls), so that most typed programs still run native code as a build makes them.
- **What it leaves.** A short function that something compiled calls is still entered from the bytecode too, at a loss there: not entering it from the VM is the runtime's choice, and needs the entry's size in its row. None of the 43 cases of the regret set has an entry or a body that either rule removes (the one entry among them is `fib`'s, which calls itself).
