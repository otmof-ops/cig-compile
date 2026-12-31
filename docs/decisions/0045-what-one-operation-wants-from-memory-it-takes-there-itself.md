<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0045: What one operation wants from memory it takes there itself

**Status:** accepted and built, 2026-12-31 (otmof-ops/cig-script#388)

- Related: [0011](0011-our-own-back-end.md) (cig Flint, and its passes), [0032](0032-a-map-has-the-shape-of-the-literal-that-made-it.md) (a map's shape), [0041](0041-what-was-asked-of-an-item-is-known.md) (what needn't be asked again)

## Context

cig Flint had each word that it reads in a register, on both machines. On aarch64 there's no other way. x86-64 compares a register with a word of memory in one instruction, adds one to it, or adds a constant to the word where it lies.

**How often that would do was counted** in a million single steps of 29 programs: ten everyday ones, the twelve ports of Are We Fast Yet, seven of `bench/compute`. An instruction less isn't always a step less for the processor, so what each form costs was measured by itself, in a loop on a Lion Cove core (Core Ultra 7 255H):

| | instructions saved each time | of the processor's steps | share of all instructions |
|---|---:|---:|---:|
| a word that is read for one operation (`cmp r, [m]`, `add r, [m]`, `addsd x, [m]`) | 1 | 1 | 1.4% |
| an item's place, sixteen bytes times its index (`[r + 2i * 8]`) | 1 to 2 | 1 | 1.2% |
| a byte compared with a constant (`cmp byte [m], 5`) | 1 | **0** | 1.6% |
| one holder more (`add qword [m], 1`) | 2 | 1 | 0.6% |
| one holder less, and whether that was the last | 3 | 1 | 0.3% |

## The decision

All three are passes from IR to IR, for x86-64 alone. What they make is held to the function that went in by the IR's interpreter, as all passes are.

### 1. A read that one operation uses stands in front of it, and is said in it

**It goes past what reads and reckons, never past what writes:** a store or a call. The one that uses it may be blocks further on, if nothing writes on any way there and it's in no loop that the read isn't in. The emitter leaves such a read alone until the next step, which takes it as its second operand ([`flint/reads.rs`](../../crates/cig-codegen/src/flint/reads.rs)).

**A cold block reads again.** What the way that runs has just looked at is mostly what a cold block wants to know too: the kind of a value that isn't the expected one, or how long the list is whose end was missed. Where nothing writes on any way there, such a block has a read of its own at its beginning. So the way that runs has one user left, and needs no register for it.

**The bits of a float are read as a float,** where nobody wants them as an int.

**A shape is compared as the four bytes that it is.** The word of a map and the one of its literal were eight bytes wide in a body, for the sake of a number that no map has: -1, where the literal had made none yet. No map's word is zero ([0039](0039-the-fields-of-an-object-lie-in-its-block.md), section 1), and the literal's place in the code is zero until then. So that is the number, and the comparison reads the map's word itself. Nothing is chosen any more where a body begins.

### 2. What is added to a word is added in memory

A block's holders are counted in a word of its own. One more was a read, a sum and a store. It's one instruction now. One less asks first whether that was the last one, and the flags of the same instruction answer it. So the count goes down before anybody knows. Where it was the last holder the word is put back, since whoever lets go of the block reads it again ([`flint/counts.rs`](../../crates/cig-codegen/src/flint/counts.rs)).

The IR has two operations for it, `AddTo` and `AddToCmp`. No emitter of cig's says them. The pass makes them of a read, a sum and a store that nobody else looks into.

### 3. An item is read by its index, where the loop writes no item

An item lies sixteen bytes times its index behind the first one. An address may have a register times eight at most, so twice the index is made ahead, in one instruction where a move, a shift and a sum were three. Each read of the item says the rest, and so does a read of another list at the same index ([`flint/places.rs`](../../crates/cig-codegen/src/flint/places.rs)).

**A word that was written a moment ago is read for nothing, if both sides say its address by a register and a constant.** A Lion Cove core knows then without looking that it's the same place: a loop that adds one to such a word takes 1 cycle a turn. With an index on either side it takes 6.1. (On the two smaller cores it makes no difference.) Programs that change two items over and read them again in the next step do hardly anything else.

So this is done only in an innermost loop in which no code that runs writes an item, or in a function that writes none, for what is in no loop. A store always makes the address first.

## What it gives

Against the same compiler without them, on the fast core, over five layouts of the stack and the heap (the mean of their ratios; a single layout is off by 1 to 3% either way):

| program | instructions | cycles |
|---|---:|---:|
| two tables, multiplied | 0.92 | 0.90 |
| List | 0.90 | 0.91 |
| NBody | 0.89 | 0.92 |
| Towers | 0.82 | 0.93 |
| Json | 0.94 | 0.97 |
| a way through a graph | 0.93 | 0.97 |
| Permute | 0.93 | 0.98 |
| Queens | 0.91 | 0.98 |
| CD | 0.93 | 0.98 |
| Bounce | 0.91 | 0.97 to 1.02 |
| Storage, Mandelbrot, tokens of a text, a table of text, Sieve | 0.97 to 1.00 | 0.99 to 1.00 |
| **mean of the 15** | **0.93** | **0.97** |

Each part by itself, in the mean of the 15: reads 0.990 of the cycles, counts another 0.990, shapes another 0.990. The index gives two tables 0.94, NBody 0.97, and nothing to the programs that write the items they read. The machine code of the largest corpus script, a program of 13,000 lines, is 5% smaller, nearly all of it by the counts.

**Bounce goes by where its loop lies.** A loop begins at a multiple of 32, and Bounce's takes 3 to 5% longer if that's the second half of 64. No other of the 15 tells the two apart. With every loop at a multiple of 64 Permute, Sieve and List took 1.01 to 1.02, since what fills the way up to a loop is run each time that somebody comes to it.

**To compile takes less than before.** The passes change a function in its own place now: a step that stays is moved and not copied, and what goes and what comes is done in one go ([`Function::edit`](../../crates/cig-codegen/src/ir.rs)). In instructions, with all three parts in: a script of 86 lines 0.98, one of 154 lines 0.96, the one of 13,000 lines 0.95.

## What was tried and left

**A byte compared with a constant in memory.** Such a comparison doesn't fuse with the jump behind it, so it takes one more of the units that reckon. On the small cores it gave about 2% more. On the fast one Sieve took 5% longer, and its inner loop by itself 2.87 cycles a turn for 2.51, at each of eight places in memory.

**An index in every address.** Without the rule of section 3 Towers took 1.03 of its cycles and Permute 1.02, with fewer instructions than before. Each of them takes an item out of a list that it put there a step earlier.

**Questions left out altogether.** The fast core gets through 6 to 8.6 instructions of these programs in a cycle, and a little less of one thing changes little while the others are at their limits. To know what a whole kind of question costs, programs were built without it. **That is wrong code, made for this table and never shipped:** a list's end isn't noticed in it, nor an int that has grown too large.

| without any question about | fast core | small | smallest |
|---|---:|---:|---:|
| overflow, in a sum or a difference (11 programs) | 0.992 | 0.979 | 0.957 |
| steps that are left (11) | 0.994 | 0.994 | 0.978 |
| a list's bounds (15) | 0.974 | | |
| an item's or a field's kind (14) | 0.948 | | |

So nothing here works out which sums can't overflow. It would take Sieve 5% further at the most, and the others nowhere.

## How it's held

- **By hand** (`ir/held.rs`): what may write between a read and its user, a store, a call, one of two ways; a cold block behind each of them, and one that writes before it reads; two reads for one operation; counts that are nearly a holder's; items that a loop reads, and writes this one or the next, whose index is another one by the time of the second read, or whose address is wanted by itself.
- **The random functions** read words for one operation, with steps between the two that write there every now and then, count as holders are counted, and read items. Three tests hold that there are enough of each.
- **Planted mistakes:** twenty-seven. A read goes past a store, a call, one of two ways, what a block between writes or what its own block writes behind it. A cold block reads again though something wrote. The registers of an address aren't held until the read, an operation is given two, or a question's sides are changed and the question isn't. A count isn't put back, another number or another word passes for it, somebody else wants what it was or what it is, a block has two ways in, or something reads or writes the word in between. The index counts four times and not eight, its register isn't held until the read, it's taken for the address, a read by it goes past a store or isn't one for whoever counts, or twice the index is three times that. A step is put in behind the one it belongs in front of, the steps that are left out are other ones once others are put in, or a cold block goes on with what the way that runs has read. The functions by hand and 3,000 random units see each of them.

## What would undo it

A processor on which a word read by an operation costs a step of its own.
