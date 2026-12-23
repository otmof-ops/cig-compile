<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0011: Our own back end: a small IR, one pass with registers by loop, and ways out as tables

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
- **A way out as one instruction**: a pc, a kind (at, raised, defect, a held guess, or ask the runtime and go on), the variables to write to the frame with their types, and where to go on.
- **A guard does not end a block.** It is an operation with a way out.

The `Backend` interface takes a function of this IR and gives machine code with its landings, relocations and traps. #144 says "CIR and its plan in". That cut would give each back end its own copy of the emitter, 7,700 lines of what is right, and they would drift apart. The IR is where the two can be compared instruction by instruction.

### 2. Cranelift behind it first, with the same bytes

Cranelift's side turns a variable into a variable of its frontend, and a way out into the code the emitter makes today. For the whole corpus and both machines the section is the same, byte for byte. That is step O2, and nothing else is in it.

### 3. What says what the IR means comes before the first machine code

- **A checker**: every value defined before its use on every way, types, and a way out that names only variables that are live.
- **An interpreter**, which runs a function on a frame and against a runtime made up for the test.
- **Random functions**, valid by construction, each run by the interpreter and through Cranelift.

### 4. The baseline: one pass, registers by loop

- **A loop's registers are given out before the loop is emitted.** Innermost first: the variables the loop itself uses, the most used first, until the machine's registers are gone. A variable has one place for the whole loop. Every other variable is used from its home.
- **A way out is never a use.**
- **What an instruction needs for itself** comes from two or three registers that are kept back.
- **No SSA, no intervals, no interference.** Where two ways meet there is nothing to repair.
- **It starts complete and slow.** The first version keeps every variable at home, which is right for every program and is measured at 1.18. Registers then come loop by loop, each step measured.

### 5. Ways out are rows of a table

A guard is a compare and a jump to a stub of a few bytes that says which row is meant. One routine in each section saves the registers, reads the row, writes the frame, and stops or asks the runtime. After an answer it puts the registers back, reads what the instruction wrote and compares its tag. The table and the routine are bytes of the section's code. **The section format, the interface and the loader do not change.** No stub is a call that is never returned from, so a machine that keeps a second stack of return addresses (#40) has nothing to complain of. A call that a loop makes in every turn is not seldom and stays code in line.

By the counts of six programs this takes the code to about 0.27 of its size. It is an estimate, and the first thing O3 has to show.

### 6. Own encoders

About 60 instructions a machine, one function for each shape. They are tested against tables that an assembler made once, every register in every place and the edges of every immediate, and that are checked in. No crate for encoding ships.

### 7. The optimizing tier reads the same IR

It builds SSA from it (Braun et al.) and allocates by linear scan, with ways out that are not uses. What it has to beat is the baseline. Its passes are chosen when the baseline has been measured.

### 8. The order, and what each step has to show

| | | shows |
|---|---|---|
| **O2a** | the IR, and Cranelift behind it | the same bytes over the corpus, for both machines |
| **O2b** | the checker, the interpreter, random functions | planted faults in Cranelift's side are found |
| **O2c** | `--backend`, `CIG_BACKEND`, the back end's name in cache keys, programs and run records | |
| **O3a** | the x86-64 encoder | complete against its tables |
| **O3b** | every operation, with everything at home; ways out as tables | the suites with both back ends, zero differences; the size of the code |
| **O3c** | registers by loop | #144's speed gate |
| **O4** | aarch64, the same three | the same |
| **O5** | the optimizing tier | faster than the better of the two |

One machine is finished before the next is begun. That is what the studies of others say most plainly.

### 9. The gates are #144's

Correct, fast, quick to compile, complete. On a target where one of them fails Cranelift stays the default. After a switch `--backend cranelift` stays for as long as the suites run it, and it is what a user can fall back to.

**What would make us stop**: if O3b's code is not under half of Cranelift's size, or O3c's is slower than Cranelift's on the compute set after its own loops have been looked at, this record is opened again before O4.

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
