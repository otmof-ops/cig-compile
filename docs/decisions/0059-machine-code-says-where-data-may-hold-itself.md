<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0059: Machine code says where data may hold itself

**Status:** accepted and built, 2027-01-01 (otmof-ops/cig-script#388, otmof-ops/cig-script#408)

- Related: cig-script's decision 0050 (what holds itself goes when nobody can ask for it), [0036](0036-machine-code-fills-what-the-runtime-makes.md) (what nobody reads again gives its own holder), [0038](0038-what-a-call-is-given-is-lent.md) (what a call is given is lent), [0054](0054-a-value-that-moves-takes-its-holder-along.md) (a value that moves takes its holder along)

## Context

A tree whose nodes name their parent never loses its last holder. The runtime finds such things: it writes down whoever may have closed a ring when something is put into a list or a map, and looks from time to time which of them nobody else has. Machine code puts things into lists and maps by itself, and nobody hears of it. So it has to say so, and a program without any ring shouldn't pay for that.

Each list and each map says of itself where it leads, in two bits of its head: nowhere, it's on the runtime's list, or nobody knows. That's enough to answer most of the time.

## The decision

([`body/walk/objects.rs`](../../crates/cig-codegen/src/body/walk/objects.rs))

### 1. The two blocks are asked first

Behind each store of a list, a map or a function:

- **The receiver is on the list:** nothing comes of it. Three instructions. Whoever is asked for often ends there.
- **Nobody but the body's own register has the receiver:** nobody leads to it. Six instructions, and this comes first where a register's place holds it.
- **The receiver says nothing, and what is stored says anything:** a ring would come by one that is on the list. Six.
- **The receiver says that it leads nowhere:** it says nothing any more, if nothing counts on that. Otherwise the runtime finds out.

What is left is a call into the runtime, in a block that seldom runs.

### 2. What the body knows by itself costs nothing

- **What was read out of the receiver, and still lies there,** makes no ring at another place of it: each step of a sort or a heap.
- **Of two things that were made here a moment ago** nobody else has either. So a literal in a literal, and a field that is filled right behind, are asked about by nobody. The picture knows them as long as no ways meet and nothing gives anybody else a name for one.
- **A literal of numbers and texts** says at birth that it leads nowhere. So does an object whose class says it, if something counts on that already: a class is a map of functions that captured nothing, and all its objects name it.

### 3. Whoever is being put together has nobody else yet

`node.kids.push(made(n))` makes a tree from its leaves upward, as every parser does. What it gets is large and says nothing of itself, and the runtime would go through some of it at each push. But nobody has `node` but the variable, and nobody the list but `node`. So before the runtime is asked, the body follows the way from a register's place down to the receiver: nobody else has any of them, no function captured one, and each still lies where the next one was read from. A call may have come in between, so that is asked, and not remembered.

A tree of five thousand nodes that is made that way took 1.57 of the instructions without this, and takes @PLAINUP@.

### 4. A register that is only lent something hangs on a holder

The runtime counts holders when it looks, and a register that is lent a value is none ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)). So whatever such a register is read for later has to be held by something that a look comes across: a register's place, or whoever called.

It was so everywhere but in one case. `r = x.v; r.back = x`, and nobody reads `x` again: [0036](0036-machine-code-fills-what-the-runtime-makes.md) lets the register of `x` give its holder to the field. From there on `x` is held by `r` and `r` by `x`, and by nothing else, while `r` is still read. That did no harm as long as nobody looked for such things. A look would let go of both. **So no register gives its holder into something that is only held by way of what goes in,** and [0054](0054-a-value-that-moves-takes-its-holder-along.md) lets no value wait there with one holder for two places. The fenced heap found it, with a look at each store.

While a value is on its way from one place to another both have it, with one holder between them. It's counted for both as long as the runtime is asked.

## What it costs

Programs without a ring, beside the same compiler and runtime without it:

| | instructions | cycles | machine code |
|---|---:|---:|---:|
@CCTABLE@

**Towers** is the one that pays for asking. A move takes 105 instructions in 16 cycles, as many at a time as the processor can, and three of its stores have a question:

| | instructions | cycles |
|---|---:|---:|
| no question | 516.2 M | 79.8 M |
| three: the pile twice, the disk once | 574.0 M | 88.1 M |
| the disk alone | 550.0 M | 86.2 M |

The pile is on the list after its first few moves, so the two about it are three instructions each. The one about the disk is whether anybody else has it: six. To have them away the compiler would have to prove that disks only ever form chains.

## What else there was

- **To ask whoever holds the receiver in every case,** also where the runtime isn't asked. It answered nothing in any port.
- **A bit for each shape,** whether its objects ever led to anything but their like: cig-script's decision 0050.
- **To count what a register is lent once more around each call into the runtime.** That's what is done where something is let go of. It takes a way out of the body at each such place, for the value whose last holder went meanwhile.

## How it's held

@CCHELD@
