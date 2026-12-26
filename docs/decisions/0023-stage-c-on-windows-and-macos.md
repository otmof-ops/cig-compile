<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0023: Stage c programs on Windows and macOS

- Status: accepted, 2026-12-26
- Issues: otmof-ops/cig-script#349, otmof-ops/cig-script#339; #144 (O6)
- Related: [0006](0006-native-code-in-a-program.md) (the section, the loader, the calling convention), [0011](0011-our-own-back-end.md) (the back ends and their gates), [0016](0016-our-own-on-x86-64.md); cig-script's decision 0024 (how the runtime gets machine code into memory on these systems, and what it does where one refuses)

## The question

A program's machine code was loaded on Linux alone. A program for Windows or macOS was a stage `b` program, and 0006 says such a target gets a record of its own. The runtime has a loader for Windows on x86-64 and for macOS on both processors now. **What does the compiler make for them, what may that code take for granted there, and what holds it?**

## The decision

### 1. One machine code a processor, whatever the system

The generator is told the processor and not the system (`native_of` in `src/build.rs` takes an `Arch`), so a script's `native` section for Windows, for an Intel Mac and for x86-64 Linux is the same bytes, and so is the one for aarch64 Linux and for Apple silicon.

That stands on the calling convention being one a processor: System V's on x86-64 and the ARM standard's on aarch64. The runtime's functions between machine code and the VM are declared with it on Windows too, where the system's own is another. Machine code calls nothing but those functions and itself, so it never meets the system's convention.

**A convention of Windows' own was not taken.** It would be a second register order, a second set of kept registers and 32 bytes of home space at every call, in both back ends, for code that never calls the system.

### 2. What Windows asks of the code beyond what Linux does

- **A stack is met a page at a time, in order.** Windows commits a stack through one guard page below what is committed, so a page that is stepped over is a fault and not a growth. A function with a frame of more than a page touched each page already. One with a frame of *exactly* a page did not, and its first call would have written its return address below the guard page. cig's own back end touches that one too now, as Cranelift's probe does (`a_frame_of_exactly_a_page_is_touched_before_it_is_taken`, held on the bytes).
- **Nothing lives below the stack pointer.** System V grants a function 128 bytes there and Windows promises none. Neither back end uses them. The compiler of the runtime would, in the functions declared with System V's convention: `.cargo/config.toml` turns it off for builds made here, as cig-script's does for its own.
- **An unwind record and a sealed mapping** are the loader's: cig-script's decision 0024, section 1.

### 3. The best stage there is `c`

`--stage c` is made for `x86_64-pc-windows-*`, `x86_64-apple-darwin` and `aarch64-apple-darwin`, and a build with no `--stage` makes it where the runtime says it runs stage `c`. cig 1.26.0's release says so on Linux alone, so a build with that release makes a stage `b` program there, as before; the next release's runtimes say it on all three systems.

Three targets stay at stage `b`:

- **Windows on ARM:** the runtime has no loader for it.
- **`universal2-apple-darwin`:** one file for two processors carries one payload, and would need the code of both in it. The programs for each Mac on its own have theirs.
- **32-bit ARM and FreeBSD:** as before.

### 4. What holds it

The suite holds every stage `c` program to the tree-walker on every system: output, errors, statuses, burns, and the step at which a budget ends. What differs a system is how much else is built, and CI's workflow says it where it is decided:

| | Linux, both processors | Windows, x86-64 | macOS, both processors |
|---|---|---|---|
| cig's scripts, and the generated programs of all kinds | yes | yes | yes |
| `.cigar` programs | yes | yes | yes |
| each program built again with a body for every function | `every`, `every-checked` | the same | `every-checked` |
| made by both back ends, and from six kinds of profile | yes | no: the same bytes | no: the same bytes |

Before this was merged GitHub's machines ran the suite over cig's scripts and the generated programs: 5,737 comparisons on `windows-latest` and as many on `macos-15-intel`, and 4,540 on `macos-latest` (Apple silicon), none different, with machine code in 367 of the programs. On Apple silicon 125 of the 125 typed ones said they had loaded it.

**Whether machine code ran is asked, and not believed.** A runtime that fails to load a section runs the bytecode and says the same things, so a suite that only compared would pass with nothing loaded. The suite asks every stage `c` program whether it took its machine code (`CIG_INTERNAL_NATIVE_STATS`), and fails where fewer than half of the typed programs that have some did.

## What it costs

- **A program for these systems grows** by its machine code and the padding before it (0006, section 1).
- **A start copies the code** where Linux maps the program's file: 7 to 9 microseconds for 16 KB, 47 for 256 KB (cig-script's decision 0024).

## What would change it

- A loader for Windows on ARM: the code would be the one aarch64 has.
- A system that asks for something of the code that only it needs, beyond section 2: the generator would then have to be told the system, and "the same bytes" goes with it.
