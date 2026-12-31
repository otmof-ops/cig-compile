<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0018: A function and what it calls are compiled as one

- Status: accepted, 2026-12-25
- Issues: otmof-ops/cig-script#339 (step 4b), otmof-ops/cig-script#279 (S5), otmof-ops/cig-script#256
- Related: [0017](0017-a-small-function-is-written-where-it-is-called.md) (a small function on numbers), [0013](0013-a-value-inside-a-value.md) (views of lists and maps), [0010](0010-guesses-in-the-generator.md) (guesses, and what a mark takes); cig-script's decision 0018 (the runtime's half: a call in place has a frame when somebody looks)
- Research: cig-script's [calls.md](https://github.com/otmof-ops/cig-script/blob/main/docs/research/calls.md); [study 06](../research/studies/06-swift-ownership-and-arc-roc.md) (a parameter a function only reads needs no share of its own)

## Context

A small function on numbers is written where a loop calls it ([0017](0017-a-small-function-is-written-where-it-is-called.md)). It can be, because nobody sees what it does before it returns: where machine code cannot go on, it forgets all of it and the runtime makes the call.

Most functions that programs call in a loop are not like that. They read a list, look into a map, append, build a text. Half done, such a function has done something, so its machine code has to be left in the middle, and the bytecode has to go on there: in the callee, on a frame the call would have made, at the instruction that could not be done.

## The decision

### 1. One function, on one row of registers

A `callf`'s callee has its `R(0)` in the caller's `R(A + 1)`, inside the caller's own frame. So the instructions of the callee can stand where the call was and work on the registers the call would have given them, and the two are one function with one row of registers.

**That one function is made as bytecode** (`splice.rs`): registers, constants and jumps numbered anew, a `ret` as a move to the call's `R(A)` and a jump behind it, nulls written where the callee may read a register it has not written. Then every pass reads it as it reads any function: types, guesses, views, the plan, the generator. None of them has a case for calls. What a caller knows goes into the callee by itself (a list in view stays in view, an argument's type is known), and what the callee makes comes out the same way.

Two things have to know better. A pc that the runtime is told is the callee's own, so each instruction has the place it is from beside it. And the interpreter runs no stretch across a call's edge.

### 2. What the runtime is told

The body's tables have a row for each call in place, and the machine code says which one it is in before it has the runtime do anything there, or stops there. The runtime makes the frames then, and only then. All of that is cig-script's decision 0018. On its fast way, a call in place costs nothing.

### 3. An argument is lent

A call copies its arguments. For a list, a map or a text that is a count up and a count down again, each a call of the runtime: as much as most of these functions do. So where the callee only reads an argument, and a `mov` put it there, the `mov` is left out and the instructions read the caller's register.

The runtime knows nothing of it. For the one instruction it runs in its quick way, the argument's register shows the caller's value: the same bits, counted by the caller's register alone, there while the runtime reads them and gone right after. For whatever may end the frame (an instruction the interpreter runs, a stop in the middle) the register gets a real copy first.

A register that carries a cell lends nothing: a variable that a function shares with one inside it, and so the name of a function that names itself. What is lent is read in its register's place, and there lies something older than what the cell has. The `mov` out of the cell stays, and is machine code.

What a call gives is handed over in the same spirit: the callee's register is moved from, not copied and freed.

### 4. Which functions

A frame of it has to be its registers and nothing beside them, since the runtime makes one from the bytecode alone: no `try` with a record, no burn, no cell. (One that makes functions can be in place since 2026-12-26: section 7. One with a `try` since 2026-12-30: section 8. One with a loop since then, too: section 9.) It has 40 instructions at most, calls in place nest three deep, all of them add 200 instructions to a function, and one that calls itself goes in once. A function that has a burn has no calls in place, nor has one where a call ends a cell of the function's own ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 9): the runtime ends it where it makes a frame. One that has a `try` does: its table names pcs of its own, and they go where the instructions went, with those of the calls between them. An error in a call in place leaves machine code there, and the runtime makes the frames of the calls it is in, so it comes to the `try` as it would without machine code.

**A call of itself that stays a call has the function's short way in front of it** (2026-12-30). `if disks == 1 { .. } else { .. }`: half of the calls of a tree or more end at once, and each of these was a whole call. Where a function begins with a test of its arguments, calls itself twice or more on one side of that and is soon at its end on the other, a question asks in the caller what the test asks. Where the arguments take the short way its instructions are there, up to 24 of them with those in front of the test. Where they don't, the call is made as if nobody had asked.

- The question looks at arguments alone, and at numbers that stand there for good. So whatever the function does in front of its test it does once, on either way.
- A function with a `try` has none: an error on the short way would be for a catch that isn't there.
- The short ways have a sum of their own, 300 instructions with what they call. So they take no room from what is in place without them.
- It is no part of the call: machine code that leaves at one stands in front of that, and the interpreter makes it.
- The short way counts its own steps, and is a call in place to the runtime like any other. In place of the long side an instruction stands that leaves to the interpreter. Nobody comes to it who was asked before.
- Only the function's own body has it. Whoever calls it from outside does so with a tree in front of it.
- Behind the call the machine code goes on with what the call left, and the short way is made to fit that. So the call's own way doesn't pay for the other one.
- The first level of such a function is in place already. So it depends on the height at which a tree is entered whether its leaves are calls. At the one height it is entered at, this wins nothing and costs 3 to 6%; at the other it saves 16 to 46% of a walk over a tree or of the discs of a tower. Which one a program gets is chance.
- It takes no part of the depth that calls in place nest to, since otherwise what it calls would be calls again.

### 5. What the plan weighs

A call in place weighs what the callee's instructions weigh, one by one, each as often as a call comes to it. That is new: **a function's straight code is weighed by how often each part runs**, both ways of a test alike, where all of it used to count as run. With it goes a price for having a body at all (`Costs::beside`, 130 units): a call of a function whose body it never comes to costs the VM 363 machine instructions more than with none.

**With no profile, only loops have calls in place.** Nothing says then how often a function is called, and a large program has hundreds with a call in their straight code. cig-orchestrator's native code would be 711 KB for it, with 96 bodies, and each start reads all of it.

### 6. What a body may take for granted where it is entered

The VM hands a frame to a body at a loop's start and after a call, and the bytecode may have run the calls of that function until then. So **where a body is entered, only what the function's own bytecode proves is taken for granted.** The one function knows more: that a callee left a number in a register, say. The bytecode left something else there, or nothing.

Two rules follow, each from a defect the suites found:

- A register that the one function takes to hold a number, and the function by itself does not, is freed where a body is entered. An argument that a call had there would otherwise be written over and never freed.
- Whether a register is read again is asked by each way a jump goes, and not of the instruction as a whole. A loop's variable is written where the loop goes on and not where it ends. Asked of the whole instruction, a register counts as read again when nobody reads it, and a body would look for a number in it that only a callee's machine code puts there.

### 7. A function that makes functions (2026-12-26)

At first a function with another one declared in it stayed a call. Nothing in its frame asks for that. What a function value captures is a copy of what a register holds: a variable that is written after it was captured lies in a cell, and a function with cells is a call as before. So the runtime makes the value from the registers of a call in place, in its quick way, as it makes a list there. What is captured is shown in its registers first, and that includes an argument that is lent.

One thing only a frame has: what the maker captured itself. A function that hands such a variable on to one it makes stays a call.

`closures` makes a function in each of its 100,000 turns and calls it. Warmed, it takes 0.535 of the cycles and 0.510 of the instructions it took, since both calls are in the loop's machine code now. The seven other programs measured with it are where they were (0.99 to 1.01).

### 8. A function with a `try` (2026-12-30)

The VM keeps no record of a `try` in most functions (cig-script's decision 0038), so a frame of such a function is its registers and nothing beside them. It's written in place as any other.

Its handlers come along. Each gets the pcs that its `try` has in the one function, the catch's too, and is one more in that function's table. The passes read this table as they read any function's. So what the catch reads is alive at each instruction in the `try`, an argument that was lent as well, and is in the frame wherever an error leaves the body.

No machine code leads to the catch. An error leaves the body, the runtime makes the frames of the calls it's in and offers the error to them, the innermost first. Then the bytecode runs the catch and the rest of the function, and the caller up to the next place where it can enter its body. For the caller's body the error counts as a failed guess, like one that a `try` of its own takes: a loop in which a call raises in every turn is given up.

A function that the VM keeps records for takes none with a `try` in place: the interpreter would run each `try.enter` of it.

| what the function does that a loop calls in each turn | instructions | cycles |
|---|---:|---:|
| `try { snuff i * 2 } ashtray e { snuff 0 }` | 0.30 | 0.48 |
| `roll open = 1; try { snuff a + open } finally { open -= 1 }` | 0.26 | 0.28 |
| `try { snuff odd(x) } ashtray { snuff 1 }`, and `odd` raises once in fifty calls | 0.65 | 0.72 |
| the same, and `odd` raises each time | 0.95 | 0.93 |
| `try { snuff a[i + 3] } ashtray { snuff 1 }`, and there is no such item | 0.96 | 0.97 |
| an everyday script that reads records with errors in them | 0.87 | 0.91 |

Machine instructions and cycles in builds as they ship, against the build in which each of these is a call. The other 74 programs measured (the kit's, `bench/compute`, the everyday ones and twelve of Are We Fast Yet) run the instructions they ran, within 0.1%.

### 9. A function with a loop (2026-12-30)

A frame says in how many loops its function is, and machine code said that at each `steps`. The runtime finds it by the place in the bytecode now (cig-script's decision 0018, section 2). So a frame of a function with a loop is its registers and nothing beside them, too.

**It goes in place if it calls nobody and has 60 instructions at most.** What one with calls takes is its calls. In place of a call it would be there once more, with all that it calls. Counted over the twelve ports of Are We Fast Yet and 25 programs that compute, against no function with a loop in place:

| in place | instructions of the ports, in the mean | their machine code | that of the 25 |
|---|---:|---:|---:|
| only the short way of one that calls itself (section 4) | 0.973 | 1.01 | 1.00 |
| and each that calls nobody, up to 60 instructions | 0.953 | 1.03 | 1.00 |
| the same up to 80 | 0.954 | 1.05 | 1.00 |
| each up to 80, with what it calls | 0.939 | 1.30 | 1.06 |

List takes 0.78 of the instructions. Permute takes 0.72: it has a loop and calls itself, so it had no short way until now. With the calling ones in place too the ports take as many cycles as without them (0.940 for 0.937), and the code of Permute and of Queens is 2.7 times as large.

- **They have a sum of their own,** 150 instructions, as the short ways have.
- **Nobody gets into such a loop from outside.** The VM enters a body at an instruction of its own function. When machine code is left in the middle of the loop, since a guess failed or since the run looks at what is due, the runtime makes the frame, and the function's own body goes on at the loop's next turn. So the function has a body where its loop pays, whoever has it in place.
- **A way out in front of it leads back to the call.** Registers of a loop are read before anything has written them, so machine code makes them null first. The steps of the whole block are asked for there ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)), and where the run has none left the bytecode goes on at the call. So the function that is called has to lie where the call has it until the one in place has begun, though the question in front was the last to read it (`about_to_be_called` in `walk.rs`). `walk/back-to-a-call-of-a-value.cig` leaves there when its code is given out a few steps at a time.
- **What waits goes before it begins.** Something older in a register's place goes when another value takes the place, and in front of a call at once: what is called may make something as large ([0038](0038-what-a-call-is-given-is-lent.md)). A function with a loop may do that in place as well (`Walk::makes_way_in_place`). One without makes a few small things at the most, so nobody asks there.

### 10. A function that writes its caller's variables (2026-12-30)

Most scripts are written so: a few variables at the top, functions that write them, and a loop at the top that calls those. The caller shares these variables, and has its calls in place where none of them ends a cell of its own ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 9). But a function that has captured something is called through a value, and only a profile said which one that is. Where there's none the program says it now, if one function alone can come to that call (`reach.rs`). In front of the function stands the question whether it is that one, so the program needn't be right.

The function in place may write a variable while its caller still has what that held, or while it reads an argument that came from there. The variable itself lends nothing (section 3). What was read out of it is lent like what comes out of a map: whoever still reads that gets a holder before the variable has another value.

**Nobody has counted these calls, so less goes in place of them.** A function that calls others has captured them, and with no profile it was a call itself until now. The program knows of nearly all of these calls whom they reach. With all that fits in place, three deep, Havlak of Are We Fast Yet took three times the work to compile and ran no faster, `json` ran 2% slower, and the machine code of cig-orchestrator's script grew by a quarter. So with no profile:

- the function has 20 instructions at most, and not 80 ([0031](0031-larger-functions-are-written-in-place.md)), or 40 where the call is in a loop of the function that makes it. A run comes to such a call again and again, and to one outside of every loop once;
- what it calls in its turn goes in only where every run of it comes to that call;
- those together add 100 instructions to a function at most, and not 600. With none of them `cd` and a loop that makes functions ran 4 to 5% slower, and with 200 nothing ran faster.

What each of these limits costs and buys (47 programs: the ports of Are We Fast Yet, `bench/compute` and ten everyday scripts, built with no profile; instructions are the mean of their ratios to the first row, and the last column is the program that takes the most beside that):

| instructions a function has at most, in a loop and elsewhere | machine code, all 47 | Havlak | CD | cig-orchestrator's script | instructions | the most that one takes |
|---|---:|---:|---:|---:|---:|---|
| 40 and 40 | 5.45 MB | 2.36 | 1.12 | 6.65 | 1 | |
| **40 and 20** | 4.39 | 1.55 | 0.90 | 6.48 | 0.9999 | 1.001 |
| 40 and 10 | 4.18 | 1.40 | 0.90 | 6.47 | 1.0005 | 1.039, CD |
| 20 and 20 | 4.28 | 1.45 | 0.90 | 6.30 | 1.0000 | 1.004, Havlak |
| none in place | 3.83 | 1.23 | 0.83 | 6.10 | 1.0053 | 1.111, CD |

- **More outside of loops buys nothing.** With 40 there the five functions that set up what Havlak works on have 758,000 bytes, and 225,000 with 20. CD's `recurse` has 246,000 and 74,000: one call of a function with 24 instructions, which brings along what it calls, makes the difference.
- **Fewer there costs CD.** It asks four times whether a line goes through a square, by a function of 17 instructions.
- **Fewer in loops costs the script that everybody writes.** None of the 47 shows it, but a loop at the top that calls a function of 25 instructions, which writes three variables, takes 1.93 times the cycles where that is a call.

`tests/steps.rs` holds each program's machine code to a table, and all of them together.

With these rules Havlak takes 1.4 times the work, `cd` and `json` 1.1, NBody 1.3, an everyday script 1.0 to 1.4 and cig-orchestrator's 1.1, whose machine code is 7% longer. Nothing that we measured runs slower but NBody, by 1.7% (it calls its step from a function in place, which writes what it hands over into the frame first).

A profile has counted the calls that it speaks of, so none of this holds with one. And where a profile of runs has no record of a call it never came, and nothing goes in place, whatever the program says.

| what the function does that a loop at the top calls in each turn | instructions | cycles |
|---|---:|---:|
| `last = t; snuff len(t)`, with texts | 0.09 | 0.08 |
| `stick was = top; top = x; snuff was`, with lists | 0.10 | 0.08 |
| `if x > most { most = x }` | 0.43 | 0.42 |
| `open += 1; try { snuff a } finally { open -= 1 }` | 0.44 | 0.37 |
| `count += i`, and the loop reads `count` and sets it back | 0.47 | 0.38 |
| `if x % 3 == 0 { hits += 1; snuff true }; misses += 1; snuff false` | 0.51 | 0.45 |
| `total += x; seen[x % 8] = total; snuff total` | 0.53 | 0.50 |
| CD of Are We Fast Yet | 0.91 | 0.88 |
| an everyday script that reads records with errors in them | 0.76 | 0.92 |

Machine instructions and cycles in builds as they ship, against the build in which each of these is a call. The first two have the writes of texts and lists from [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md), section 9, in them: with the function in place and the write still the runtime's, they took 1.46 and 1.44 of the instructions.

## What it gives

User cycles against the build before, one performance core of an Intel Core Ultra 7 255H, medians of three. The first six are small programs written to measure this, each a loop that calls functions of a line or a few:

| | warmed | built with no profile |
|---|---:|---:|
| a bubble sort whose loop asks `at(xs, j)` | 0.043 | 0.045 |
| a field of cells: `near` reads its four neighbors by `cell(grid, x, y)` | 0.039 | 0.049 |
| records that move, bounce and are compared | 0.192 | 0.199 |
| a stack in a map, by `push` and `peek` | 0.239 | 0.232 |
| vectors: `plus`, `dot` and `scaled` on lists of three numbers | 0.353 | 0.382 |
| words counted in a map: `bump(m, label(w, i))` | 0.973 | 0.892 |
| a function that gets ints in one half of its loop and floats in the other | 0.353 | 0.346 |
| `spectral` | 0.980 | 0.166 |

`spectral`'s two functions had their machine code in place already where a profile said what a quotient is (0017). Now they have it without one.

The other 43 programs measured, `bench/compute`'s among them, hold no such call where their time goes. They run the same instructions within 1%, and cycles between 0.96 and 1.03.

What it costs shows in the largest program there is, cig-orchestrator, where it gains nothing yet:

| | before | after |
|---|---:|---:|
| functions with machine code, of 740 | 28 | 73 |
| their machine code | 140 KB | 414 KB |
| `cigcompile build`, instructions | 2,241 M | 3,157 M |
| the program | 20.0 MB | 20.3 MB |
| `cigo help`, instructions | 19.8 M | 20.7 M |

Its 144 calls in place are nearly all in functions that a run of `help` does not come to. A script that is warmed is compiled from what its runs did, and has none of those.

## What was considered

- **A machine call to a body of the callee.** Each side keeps its own registers and guards, and what the caller knows ends at the call. For functions as short as these that is most of the work. It is what remains for functions too long to be in place, and for recursion.
- **A form for each kind of function**, as 0017 has for functions on numbers. A form can only do what can be begun again, and none of these can. 0017's form stays for now: it holds what a loop adds up in a machine register across the call, where the one function writes it to the frame. With it, `spectral` takes 0.85 of the cycles it takes without. It goes when values stay in registers over the frame (cig-compile#144's O5).
- **Copying every argument**, as the runtime does. It is right without a rule, and it costs two calls of the runtime for each list, map and text: a function that reads two fields took more for its argument than for its work.
- **Calls in place everywhere, with no profile.** It gains nothing measurable on programs that spend their time in loops, and doubles a large program's native code.

## How it is held

- `tests/corpus/placed/`: a script for each edge (every way to fail, caught in the caller, further out and by nobody; arguments of other kinds; ways out early; a budget that ends at any step; calls nested to the limit and one past it), through every build the suite makes.
- `DIFF_PLACED_RANDOM`: random programs whose loops call small functions on lists, maps and texts that change under them.
- `tests/corpus/through/made.cig` and the loops of `DIFF_THROUGH_RANDOM` make functions, and call them at once, later, and in another loop.
- Native code that comes at any step of a run, and is left and gone back to after any number of steps: that is where a body meets a frame the bytecode left in the middle of a call.
- The audited build looks at every register it takes for granted, at every place a store was left out, and at every view it kept. Both rules of section 6 come from it.
- The one function is bytecode, so the VM runs it in the crate's own tests, beside the functions it was made from.
- `tests/corpus/walk/a-function-with-a-loop-in-place.cig`, and `DIFF_TURNING_RANDOM`: random functions with a loop, in place and called. `tests/steps.rs` holds that a loop in place goes on as machine code when it was left.
- `tests/corpus/walk/the-short-way-of-a-call.cig`: towers, permutations, trees, sums of halves, texts and Ackermann's function, whose calls end early, with errors on the short way and in the question.

## What would undo it

A row that differs and cannot be put right in the same release. Then `Bares::of` finds none, and every call is made as it was.
