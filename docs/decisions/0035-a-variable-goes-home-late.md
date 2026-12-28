<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0035: A variable goes home late, and registers are borrowed

**Status:** accepted and built for x86-64, 2026-12-28 (cig-script#388, S5: idea I137).

## Context

cig Flint gives the variables of a loop registers of their own. Outside loops a value lived in one of eight registers that a call may change, and a variable was written to its word in the frame at every write. The five registers that a call leaves as they were stood idle there.

We took five programs of Are We Fast Yet apart, instruction by instruction, beside what Node makes of them, and it looked as if values ran out of registers. A count of what each word of the frame is for said something else. In Bounce's ball step, all 114,000 stores and 89,000 loads an iteration were variables, and not one was a value that had run out. The walk (decision 0030) keeps what it knows of a field in variables, because the way aside that looks it up writes them too. Most of those words were written home and never read again.

## The decision

- **A variable's home may be behind.** What is written stays in a register. It goes home where the register is needed for something else, where a call takes it, or on a way to a block that knows of nothing.
- **A register that a call leaves as it was is borrowed where it's needed.** Its caller's word goes home there, and not at the function's beginning. It comes back where the function returns. A way that never runs out saves nothing. Loops borrow theirs the same way, so a function that returns before its loop doesn't pay for it.
- **How many are borrowed is part of what is known of a place in the code,** like where each value lies. Where ways meet, each brings the number that was agreed on there.
- **Where registers run out, the content that's asked for last on the way that runs is given up.** The new [`later`](../../crates/cig-codegen/src/flint/later.rs) knows when each value and variable is asked for next.
- **In a borrowed register a word lives over a call.**

This is x86-64's emitter alone. aarch64 has ten registers that a call leaves as they were and the same rule for variables, so the same is open there.

### It needed something else first

In builds as they ship, all that gave next to nothing at first: 0.98 of the instructions over the twelve programs and 0.994 of the cycles, and Towers took 1.08. The processor's own books said why. Of Towers' time 20% had been waiting for values, and the rewrite took nearly all of that away. But now 36% went where it had been 8%: the front end delivered too little. It goes on from one taken jump a cycle and hardly more, and the rewrite took 16% more of them. They were calls of runs of cold code, which is laid down once where several are equal, and the rewrite had made more of them equal.

Such runs have 16 bytes at the least now, and ways that end in an error are cold (decision 0011, section 5, amended). With that in place the rewrite gives what its instructions had promised.

## What it gives

As it ships, beside the build with short runs left in place; 84 programs, ten rounds by turns, one performance core of an Intel Core Ultra 7 255H, geometric means:

| | programs | instructions | cycles |
|---|---:|---:|---:|
| Are We Fast Yet | 12 | 0.976 | **0.964** |
| systems programs | 17 | 0.995 | 0.997 |
| `bench/compute` | 25 | 0.998 | 0.998 |
| programs that make things | 20 | 0.997 | 0.998 |
| large maps | 10 | 0.998 | 0.992 |

Towers takes 0.86, Permute 0.93, Queens and List 0.94, CD 0.96, Json 0.97. The largest loss is 1.9%, in a program of a few milliseconds.

## How it's checked

- **Random functions** of the intermediate form, made into machine code and held to the interpreter of that form. Hardly any of them ran out of registers before: 6 of 400. Now every eighth is a wide one, and 322 of 400 are places where registers ran out. 1.2 million units after the last change, with 7.2 million calls: none differs. Registers ran out a million times outside of loops there.
- **The caller's registers are looked at after each call,** and the stack below is filled with a number, so a word that's read before it was written differs whatever ran before.
- **The emitter's own books,** in tests: at every read of a variable whether its word is where they say, and at every way to a block that others lead to whether what that block takes to be so is so on this way. That needs no run and no luck with data.
- **Planted mistakes:** 17, all seen.

The random functions found five faults while this was built. A sixth turned out to be one of the books: they called a variable lost that had been written anew. Looking for its like showed six places where they had kept silent, and one rule took the place of all.

## What was considered

- **More registers for values alone.** That was the first idea, and it gave 0.3% of the instructions: hardly any value ran out.
- **A register for good for each variable that's worth it,** as loops have it. It gave 1.5% on the five programs where this gives 5%.
- **Two makings.** The first says how many registers the busiest way needs, and the second saves so many at the beginning. The same code, for 9% to 25% more time to build.
- **No register for good in code outside loops.** Towers and List would take 1% fewer instructions, but the code grows by 4%, and by 5% to 10% in long functions: with the context and the frame in the same registers everywhere, cold code is more alike, and equal runs of it are laid down once.
- **Constants in registers that have nothing.** 0.2% of the instructions, for one more rule.
