<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0011: Our own back end: a small IR, one pass with registers by loop, and what hardly ever runs as data

- Name: cig Flint since 2026-12-26 (otmof-ops/cig-script#339, step 4d): `--backend flint`, and `crates/cig-codegen/src/flint/` where this record says `own/`
- Status: accepted, 2026-12-24
- Issues: #144 (the back end), otmof-ops/cig-script#339 (its place in the order), #32, #40, #38
- Supersedes: [0001](0001-backend.md)'s choice of Cranelift for stage C. Its reasons stand as the record of why cig began there.
- Related: [0008](0008-native-code-on-the-vms-frame.md) (bodies and their one way out), [0010](0010-guesses-in-the-generator.md) (guesses), [0013](0013-a-value-inside-a-value.md) (views), [0014](0014-a-seldom-call-keeps-the-registers.md) (calls that are seldom made), [0015](0015-a-value-stays-sixteen-bytes.md) (the value's size), and [what a back end emits](../what-a-back-end-emits.md)

## Context

#144 records the decision to have a code generator of our own, with Cranelift beside it as the reference and, later, as a profile. It asks this record to say what shape it has, and to read eight studies first. Each measured cig's own generator where it could.

**What was measured** (one core of an Intel Core Ultra 7 255H, cig-script at otmof-ops/cig-script#376, cig-compile at #155, the compute set and the programs of `plan-costs`):

| | |
|---|---:|
| Cranelift's share of a compile, over the compute set | 77% (a third register allocation, a seventh its verifier, which is off now) |
| its share for a script of 13,000 lines | 17% (cig's own planning was half, and is fixed) |
| what loading a program's native code costs each run | 170,000 cycles, and 4 to 11 for each byte |
| machine code for one bytecode instruction | 243 bytes, 280 from a profile |
| of that code, never run in a run | **80%** |
| bytes for each place that can hand the frame back | 302, half of them moving values between the machine's stack and its registers |
| times such a place was taken, in 344 million instructions of machine code (15 programs) | 492 |
| instructions that run which load from the machine's stack | 9 to 18% |
| innermost loops that want at most ten general registers | 82% |
| cycles with every register of the VM left in its frame | 1.18 (1.10 without `mandel`, which takes 6.3) |
| cycles with Cranelift's single-pass allocator | 2.25 |
| cycles without Cranelift's optimizer | 1.09 |
| IR operations cig's generator uses | 43 |
| blocks in that IR for one bytecode instruction | 6.5 |

So compile time alone is no reason. Making `nbody`'s native code takes 64 ms, once for a script's text, in the background. The reasons are three:

1. **A way out cannot be data in Cranelift.** It does not say where a value lies at an instruction unless the value is on the stack there, which costs the path that runs. So each of cig's ways out is code, four fifths of all of it, and every run loads it.
2. **A way out counts as a use.** Cranelift's allocator keeps registers full for paths that are hardly ever taken. The innermost loops of `fannkuch` want three to five registers, and 15% of what it runs loads from the stack.
3. **What only cig knows cannot be said.** Decisions 0013 (section 8) and 0014 are both ways around that.

## The decision

### 1. One IR of our own, between the emitter and what makes machine code

The passes that decide what is right (`types`, `plan`, `live`, `unstored`, `guess`, `paths`, `marks`, `pays`) know nothing of machine code, and the emitter (`body.rs`, `lower.rs`) knows all of cig. Both stay. A body still starts from bytecode and a typed entry from CIR. What the emitter calls becomes cig's own:

- **Variables**: a held register of the VM, the context, the frame, the steps, the two words of a view. Written many times, live across blocks, each with a home.
- **Values**: defined once, used where their definition dominates.
- **The 43 operations** it uses today.
- **Blocks, of which one may be marked as hardly ever run.** That is all the IR says of a way out.

The `Backend` interface takes a function of this IR and gives machine code with its landings, relocations and traps. #144 says "CIR and its plan in". That cut would give each back end its own copy of the emitter, 7,700 lines of what is right, and they would drift apart. The IR is where the two can be compared instruction by instruction.

**Amended the same day.** A way out was to be one instruction of the IR: a pc, a kind, the variables to write to the frame, where to go on. Before that was built, what ways out are made of was counted, over 131 scripts with every function compiled. A jump out of the code that runs leads to 2.4 blocks of 22 steps in all. Nearly all of them are the same few: a variable or a constant put in the frame, a slot forgotten, a call of the runtime, what it gave compared, a variable read back. And 0.27 values made in the code that runs are used there. So nothing about a way out needs saying that a marked block does not say. A back end can lay such a block down as data by itself (section 5), the IR stays free of frames, tags and the runtime's functions, and the emitters stay as they are.

### 2. Cranelift behind it first, with the same bytes

Cranelift's side turns a variable into a variable of its frontend, and a marked block into a cold one. For the whole corpus and both machines the section is the same, byte for byte. That is step O2, and nothing else is in it.

### 3. What says what the IR means comes before the first machine code

- **A checker**: every value made before its use on every way, and the types each operation takes.
- **An interpreter**, which runs a function on a frame and against a runtime made up for the test.
- **Random functions**, valid by construction, each run by the interpreter and through Cranelift.

### 4. The baseline: one pass, registers by loop

- **A loop's registers are given out before the loop is emitted.** Innermost first: the variables the loop itself uses, the most used first, until the machine's registers are gone. A variable has one place for the whole loop. Every other variable is used from its home.
- **A way out is never a use.**
- **What an instruction needs for itself** comes from two or three registers that are kept back.
- **No SSA, no intervals, no interference.** Where two ways meet there is nothing to repair.
- **It starts complete and slow.** The first version keeps every variable at home, which is right for every program and is measured at 1.18. Registers then come loop by loop, each step measured.

**As it was built** (2026-12-24, x86-64). Three things are other than planned, each because of a measurement:

- **Values have registers too.** What one instruction of cig's loads the next one mostly wants. A value lives in a register along every block that has one way in, and a register that holds what a variable does is known to hold it. Only a value that is used behind a block several ways lead to has a home as well.
- **A way aside costs the way that runs nothing.** Behind nearly every instruction of cig's a cold way comes back in. Were nothing known there any more, everything would go home in every instruction. So the first way in that is not cold says where things are, and each other one brings them there before it goes on. That holds for every block whose ways all come from where the same was known.
- **Variables that live for a few instructions share registers** (2026-12-26). One variable a register for a whole loop leaves out the ones a turn makes and uses at once, and a hot loop has more of those than of any other kind: `nbody`'s turn hands 49 values to the blocks behind its field reads, and wrote 81 words to the stack where Cranelift's code writes 8. An x86-64 core hides that behind its store buffer. A Neoverse V3 took 1.21 of Cranelift's time. Three things together give them registers:
  - *What a block takes is a variable's* (`own/taken.rs`): each way writes it in place of naming a value, so there is one kind of thing to give a register to.
  - *Two variables that are never both asked for share a register* in a loop, and weigh together (`own/loops.rs`).
  - *A variable nobody asks for behind a call may have a register the call uses,* also in a loop that makes a call in every turn, where those registers were given to nobody.

  Who is asked for where is one analysis (`Known::lives`), and three places in both emitters check it as they go: a function in which two sharers turn out to be wanted at once is refused, so a hole in the analysis can't become wrong code. The tests' own build asks for more, behind each step of every function: a value is in no variable's place that the analysis doesn't have it in, and a variable that gets another word meets all whose places are taken. So a hole shows in any function that has one, and not only where two sharers collide. (With one such hole two sharers collided in one of the suite's 14,635 cases. This check names it in 22 of 250 random programs.) A value that was written to a variable goes on in its place only if the variable shares its registers with nobody: it would be there for longer than anybody asks for the variable. For a person's program it is then made once more with nothing shared, and the report says so (`Backend::compile_to_keep`); every test asks the strict way, where a refusal is the error it is. `nbody` writes 9 words a turn now. The three pay together: with the first alone it takes 1% longer. Two other ways were weighed. A block that starts out with its first way's registers would add a kind of entry to the state where every defect of the pass has been. And a generator that makes no such values would change every byte Cranelift gives, since the IR is the same.
- **Four passes from IR to IR go first.** An emitter says what is right for any operand, in the order that is easiest to say, and the same IR goes to both back ends. What our own does better with less is these passes' work, and each is held to the function it was given by the interpreter alone:
  - *a question that has parts is asked part by part*: "both are ints" is two branches, and so is "there is another turn, and the counter did not overflow";
  - *what is known is said*: constants, what was made before on the same values, what a branch has answered, a store of what lies there already;
  - *what only one way needs is made on that way*, and never in a loop it was not in; a comparison is asked where it is answered;
  - *a variable is written before the question that decides on it*, and the way aside puts it back. A loop's counter and the steps that are left are counted in their own registers, and `new - 1` is what was there.

### 5. What hardly ever runs is data

A guard is a compare and a jump to a stub of a few bytes that says which block is meant. One routine behind each body saves the registers, does what the block's bytes say, and puts the registers back: write a variable and its tag to the frame, ask the runtime, compare what it gave, read a register back, go on in the code. A block with a step the routine has nothing for stays machine code. So the first version may lay down everything as code, and what is worth having as data is found by counting.

**The section format, the interface and the loader do not change.** The data and the routine are bytes of the section's code. No stub is a call that is never returned from, so a machine that keeps a second stack of return addresses (#40) has nothing to complain of. A call that a loop makes in every turn is not seldom: its block is marked as lying aside, not as hardly ever run, and stays code.

By the count above such a way takes 40 bytes and a stub of 10, where it takes about 170 of machine code today. That is 0.4 of the size of the whole. It is an estimate, and the first thing O3 has to show.

**Amended 2026-12-24, when it was to be built: it stays machine code, and each thing is there once.** The bytes were counted first, of every function of 131 scripts. Nearly two thirds lay in cold blocks. A third of all were slots set to zero, because behind each question to the runtime everything known of a list is forgotten. The rest were a few dozen instructions, over and over within one function. So two things were done, and neither needs a second form of code or a routine that reads it:

- **Which words of the slots are zero is known**, over every way, loops included. A word that is zero is neither cleared nor asked. That is worth most in the code that runs.
- **A last pass lays the finished code down tight.** Where it is cold, ways that end alike have one end, and a run of steps that is there often is there once and is called, the runtime's call in it included. Everywhere a jump is as short as its way.

A way aside is its arguments then, and a call or two. The size is 0.43 of Cranelift's, what the data was estimated to give. It is code like the rest, so whatever walks through a stack, takes a sample or reads a listing has nothing to learn.

**Amended 2026-12-26: in a loop only a long run is called.** What the generator calls cold is not always seldom. A list of records takes three ways aside for every element: the register that held the last one owns memory and is given back, the element is handed over, and its fields are looked for anew. Each was a few pieces of runs, and a turn of `bench/typed/records.cigar` made five calls and five returns for them: 1.15 of Cranelift's cycles on one processor, 1.19 on another, and 0.97 with no run called at all. A run that lies in a loop is called now only where it has 24 bytes, about what the call and the return take. The scripts' code grows by 3.0% for it (by 1.2% at 16 bytes, where `records` keeps a quarter of its calls, and by 19% with nothing in a loop called). What stays is the generator's: a way that every turn takes is not a cold one, and with a declared list of records it could know.

**Amended 2026-12-28: a short run isn't called anywhere** (cig-script#388, ideas I165 and I166). A processor goes on from one taken jump a cycle and hardly more, and programs made of objects are close to that. Are We Fast Yet's Towers took 95 million of them in 133 million cycles, and 37% were calls of such runs and their returns: to let go of a value that somebody else holds as well, a body went away, called one run to look at the count and another to take one off, and came back. A function that calls itself has no loop, and its cold code comes back just as often. So a run has to have 16 bytes, outside of loops too. The taken jumps of seven programs of that suite fall to 0.79. In the build that ships all twelve take 0.96 of the cycles together (List 0.83, CD 0.89, Json 0.95, Towers 0.96), and their code is 6% longer. With 24 and more bytes they gain nothing beyond.

Beside it, a way that surely ends in an error (`cough`, `exit`) is cold now, so that the way that goes on is laid straight.

**Weighed again 2026-12-31, and not taken** (cig-script#388): ways out by a table, for the time that a compile takes. A check that fails would say which way out it is, and the runtime would write the frame from an entry: 12 bytes, and 4 for each register. What a compile takes then, in cycles and with today as 1:

| | by a table | empty, the most possible | bytes by a table |
|---|---:|---:|---:|
| `errors` | 1.00 | 0.95 | 1.00 |
| `tokens` | 0.91 | 0.87 | 0.95 |
| `table`, `template`, `graph` | 0.95 | 0.90 | 0.93 to 0.96 |
| cig-orchestrator's `run.cig` | 0.90 | 0.84 | 0.92 |

The first column is a trial: a way out names each value once, where it takes four steps today, counts no holder and empties nothing. The bytes are reckoned. Only half of what is possible comes of it, because 39% of the values that ways out store are made nowhere but there, and that stays code.

Two things speak against it. There would be two forms for good, since Cranelift doesn't say where a value is. And a wrong entry is a memory fault that no loader sees: it can check that a register is one of the frame's, and not that the value lies there.

### 6. Own encoders

About 60 instructions a machine, one function for each shape. They are tested against tables that an assembler made once, every register in every place and the edges of every immediate, and that are checked in. No crate for encoding ships.

### 7. The optimizing tier reads the same IR

It builds SSA from it (Braun et al.) and allocates by linear scan. What a marked block uses is no use. What it has to beat is the baseline. Its passes are chosen when the baseline has been measured.

### 8. The order, and what each step has to show

| | | shows |
|---|---|---|
| **O2a** | the IR, and Cranelift behind it | the same bytes over the corpus, for both machines |
| **O2b** | the checker, the interpreter, random functions | planted faults in Cranelift's side are found |
| **O2c** | `--backend`, `CIG_BACKEND`, the back end's name in cache keys, programs and run records | each chosen by its name, and the program of each verified by it |
| **O3a** | the x86-64 encoder | complete against its tables |
| **O3b** | every operation, with everything at home | the suites with both back ends, zero differences |
| **O3c** | registers by loop | #144's speed gate |
| **O3d** | what hardly ever runs, each thing once | the size of the code |
| **O4** | aarch64, the same three | the same |
| **O5** | the optimizing tier | faster than the better of the two |

One machine is finished before the next is begun. That is what the studies of others say most plainly. (O3d was part of O3b, and came after O3c because it could be counted then.)

**What they have shown so far:**

- **O2a** (2026-12-24): 214 scripts, both machines, the bodies the plan picks and one for every function, from nothing and from a profile. 2,092 compiles, 99 MB of machine code and tables, not one byte differs from the compiler before it.
- **O2b** (2026-12-24): 400,000 units of random functions, 2.4 million calls: what Cranelift made does what the interpreter says. Sixty-one faults were planted one at a time, in the IR before Cranelift sees it or in Cranelift's own. Each is found, 42 of them within 16 units and the last within 352. With nothing planted nothing is found.
- **O3a** (2026-12-24, x86-64): more than 8,000 instructions, each register in each place and the edges of every immediate and distance, are the bytes GNU `as` makes of them. Ten faults planted in the encoder are found.
- **O3b and O3c** (2026-12-24, x86-64): no difference in 9,351 comparisons of the differential suite, over every script, a body for every function, builds from a profile that tells the truth and from one that lies, and warmed runs; none in 1,330 of generated programs; and none in 8,000,000 units of random functions, 48 million calls. With our own back end as x86-64's default the workspace's other tests pass too, but for those that hold the bytes themselves.

  Random functions had to become like cig's own to find what they found: they ask and step aside into a cold block that comes back, they count, and their questions have parts. Three defects were met only once in some hundred thousand to five million units, each at a block that several ways lead to, and each is a function written by hand now. So a run of eight million belongs to every change of the pass. A unit that differs is made small by a test of its own, step by step for as long as it differs, each try in a process of its own: of 354 steps 77 were left, and the cause could be read off.

  Against Cranelift's code, over 43 programs, in the mean:

  | | instructions | cycles |
  |---|---|---|
  | everything at home | +17.3% | +29.0% |
  | registers by loop | +11.4% | +15.5% |
  | a way aside costs the way that runs nothing | +7.7% | +13.8% |
  | constants are known first, and divide as products | +5.5% | +1.7% |
  | what was made is not made again | +4.6% | +1.1% |
  | questions in parts, and what only one way needs made on that way | -1.0% | -2.3% |
  | a variable written before the question, and no store of what is there | -8.8% | -5.2% |
  | registers over every join whose ways come from one place | -9.8% | -6.2% |
  | O3d: slots known to be zero, short jumps, innermost loops on a round address | -10.4% | -6.6% |

  A compile takes 0.66 of the cycles, everything from the script's text to the section counted, and 0.59 with a body for every function. For cigo's 20,664 lines that is 0.91 and 0.64: with the bodies the plan picks, most of its compile is reading and planning. So O3c is faster than Cranelift's on the compute set.
- **O2c** (2026-12-24): `cigcompile build --backend`, `cig cherry warm --backend`, `CIG_BACKEND` for one run and cig's setting `backend` for every script. A kept entry, a program's record and a run's record each name what made the machine code. The maker of an entry is still the compiler's file, whichever of its back ends made it: a defect that is fixed is another file, and that is what takes the entries with it. `cigcompile targets` lists what each target has, the one that is taken first. One place says which that is (`BackEnd::auto`), a machine at a time. A project has no settings of its own yet, so a default for one waits until it has.
- **O3d** (2026-12-24, x86-64): 0.43 of Cranelift's size with every function compiled, which is how section 5's estimate was counted. The last pass alone took it from 0.74 to 0.50. Where a plan picks the bodies it is 0.57, because more of that code runs. The pass has a test of its own: random code is walked in both forms, with the same answers at every branch, and has to pass the same pieces in the same order.

  Two things were tried with it and are not there. To keep what is known of memory and variables over every join made the code larger and 3% slower, since what is kept takes a register all the way; with loads alone it changed nothing. Neither did variables that stay in hand over a join.

- **O4** (2026-12-25, aarch64 Linux): 8,028 instructions in 17 shapes are the words GNU `as` makes of them. The pass is x86-64's with its own selection of instructions; the loops' registers, what is known, and the checks are the same code, which a machine tells its registers. 700,000 units of random functions, 1.17 million functions, run by an emulator, do what the interpreter of the IR says, and every test of the bodies and of the generator passes with it as the machine's choice. Its code is 1.04 of Cranelift's size on the scripts of `tests/generate.rs`, where x86-64's is 0.84: equal ends and runs of cold code are not shared yet. [What it gives, row by row](../what-a-back-end-emits.md#cigs-own-back-end-on-aarch64-row-by-row).

  An emulator cannot say how fast it is, and forgives two things a processor does not: a stack pointer that is not on sixteen bytes, and code that is run before the instruction cache knows of it. So it is made where it is asked for, CI runs it on an ARM machine beside Cranelift's from here on, and section 9's gates decide the switch: `ci/back-ends.py` measures them, and the workflow `back-end-gate.yml` runs it on an ARM machine.

- **A variable that lives for a few instructions has a register** (2026-12-26, both machines; section 4). `nbody`'s turn on aarch64 writes 9 words to the stack where it wrote 81, and reads 83 where it read 155. On x86-64 it executes 2.8% fewer instructions, the typed one 4.9%; over 134 runs of the compute set, the plan's programs and the typed ones the mean is 0.995, and three have more, by 0.2% at the most. The random functions had to learn the shape first: a way aside that writes a variable of its own on both ways and reads it once behind them, several in a row, with a call on the cold way. In 70 functions of 655 variables share a register then, up to 8 in one. The first long run stopped within seconds, each of its sixteen processes at a function where a check refused the code: three ways a value comes to lie in a variable's place had been taken too short, and 400 units, the tests' own number, had not met one. None of it ran. Later runs, 438 million units on GitHub's two machines, stopped at seven functions more, and there the analysis was right and a count was wrong: the end that gives a value back never took that use down, so a cold block laid out behind it found the value still needed, and refused to write over it. Now each block is asked at its end whether every use it counted is done, that function is written by hand, and a test makes every unit for both machines on either, since a refusal needs no processor. The emitters' other books are asked behind every step since then: how many values a register has, which words of the frame are free, that a value is there once and only for as long as it is used, that no two variables' words are in one register. Within the hour they found what that very mending had broken. The word of the frame that a value had which was given back stayed on the list of free ones for the block laid out next, where it may be another value's home. The function by hand for that one gives a wrong number without the line that ends the list with its block. Eighteen faults planted one at a time are each found, three of them only by a function written by hand. The checks cost a compile a fifth and more at first, since they looked through every value at every write. They look only where a register is shared now, and a compile takes 1 to 10% more instructions than before.

- **Straight code keeps registers too** (2026-12-26, both machines). Section 4's pass gave registers to loops alone, and the code in no loop read each variable from the stack in every block. A processor that hands a store's value to the next load for nothing hides that, and others do not: on an ARM machine three programs that are one long chain of sums took 1.07 to 1.15 of Cranelift's time. A variable that eight blocks in no loop use, for each place the function can be entered at, has a register there now, one that a call leaves as it was and no loop has for another variable. The three take 0.97 to 0.98 of Cranelift's time on that machine and 0.79 to 0.93 of what they took on an Intel one; what has no such code runs the instructions it ran.

### 9. The gates are #144's

Correct, fast, quick to compile, complete. On a target where one of them fails Cranelift stays the default. x86-64 Linux has passed them ([0016](0016-our-own-on-x86-64.md)), and so has aarch64 Linux ([0024](0024-our-own-on-aarch64.md)). After a switch `--backend cranelift` stays for as long as the suites run it, and it is what a user can fall back to.

**What would make us stop**: if O3d's code is not under half of Cranelift's size, or O3c's is slower than Cranelift's on the compute set after its own loops have been looked at, this record is opened again before O4.

## Not taken

- **Templates (copy-and-patch).** They need LLVM where cig-compile is built, and they cannot keep a loop's values in registers from one piece to the next.
- **An allocator that works block by block**, such as Winch's or Cranelift's fast one: 2.25 times the cycles on cig's code.
- **Starting a body from CIR.** Its frame, its resume points, the profile and the step marks are all in terms of bytecode.
- **SSA in the baseline.** It has nothing there to give for what it costs.
- **An encoder from a crate.** The set is small, and the graduation (otmof-ops/cigar-script#50) would have to replace it.
- **LLVM** stays what #144 says: a profile for later, if the benchmarks ask for it.

## Consequences

- For some time there are two ways to make a body, and every test of one is a test of both.
- A decision that works around Cranelift still adds its row to #144. The ways out are the third.
- `docs/what-a-back-end-emits.md` is the list that "complete" means.
