<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0040: A loop over a list begins with a `mov`

**Status:** accepted and built, 2026-12-30 (otmof-ops/cig-script#388: idea I131, its second step)

- Related: [0008](0008-native-code-on-the-vms-frame.md) (how such a loop goes on), [0018](0018-a-function-and-what-it-calls-as-one.md) (calls in place), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (who holds what); cig-script's decision 0039 (a loop walks the list itself)

## Context

`for x in xs` sees each item as it was when the loop began. CigScript copies the list for that only where something in the loop may write to one ([its decision 0039](https://github.com/otmof-ops/cig-script/blob/main/docs/decisions/0039-a-loop-walks-the-list-itself.md)). In all other loops `iterprep` puts the list itself in the loop's register, and a zero for the index.

That was still the interpreter's to do. A frame was stood up for it, it ran one instruction, and the frame was looked at again: 580 machine instructions and 83 cycles for a `mov`. A loop over a few items in another loop paid that each time.

## The decision

### 1. Where the loop writes to no list, machine code begins it

(Amended 2026-12-31: or to others alone, by section 4.) `walked.rs` says which loops these are. The picture then has the list in the loop's register too, lent as behind any `mov`, and a zero in the next one. Nothing is counted, nothing is stored, and nobody is asked.

**The rule is CigScript's, and is about the bytecode.** It has to be: machine code may end in the middle of the loop, and the bytecode goes on with the list that lies in the register. And the VM may have begun a loop that machine code comes into. Whoever of them does the rest, no instruction of it writes to a list. So the generator has nothing to do where a body ends, and no guess is involved.

It looks into the functions that a loop calls by name, too, whether the call is written in place or not.

### 2. Where nobody knows what is walked, both ways end in one

It may be a text or a map, and of those the runtime makes a list. Then the loop has either in its register's place, with a holder. The first form took such a value for a list and went on aside where it was none. That cost each walk over a text 20 cycles for coming back.

### 3. What the runtime begins it begins where the body stands

Its quick door runs `iterprep` as it runs a builtin's call: the instruction jumps nowhere and counts no step. That's for texts, for maps, and for lists that a loop writes to. The older generator asks for all of them that way.

The list that the runtime made for a walk stays in its place until the next one, which fills it again. So a loop leaves it there at the end of a turn, like anything else that each turn makes anew.

**At the loop's head the list is known** (amended 2026-12-30): where its items lie and how many there are, as of a list that the loop looks into by an index. So a turn compares two numbers and loads the item. It holds where nothing in the loop runs anybody else, since whoever runs in between might change what is known of any list.

### 4. Where the loop writes to other lists, machine code looks whether it's one of them

**Amended 2026-12-31.** CigScript's rule tells a write to another list apart now ([its decision 0039](https://github.com/otmof-ops/cig-script/blob/main/docs/decisions/0039-a-loop-walks-the-list-itself.md), section 5): by registers that the loop leaves alone, and by the parameters of functions that it calls by name. Whoever begins such a loop looks into these registers once. **The generator reads the rule where CigScript keeps it** (`cigscript::walks`), of the module's own bytecode, before any call is written in place: the registers of such a call are then the ones that its function has in the body's frame.

In a body that's one comparison for each register, of two addresses, and one of a tag where a method is called and nobody knows what the register holds. If the list is there, or a map whose methods are called, the runtime makes the copy, in a block that seldom runs. A register that nobody reads any more when the loop begins isn't asked: a turn puts something else into it first.

**What the runtime begins it looks up itself,** by the same registers, in the frame. So the arguments that a call in place was only lent lie there when the runtime runs an `iterprep`, all that are still read, and not only the one that is walked.

## What it gives

The runtime walks lists themselves on both sides here. One walk, in a loop of walks:

| what is walked | cycles before | cycles now | instructions before | instructions now |
|---|---:|---:|---:|---:|
| an empty list | 88 | 3 | 590 | 22 |
| five numbers | 91 | 13 | 660 | 126 |
| three things out of JSON, of which nobody knows that they are a list | 93 | 8 | 624 | 86 |
| a word, by its characters | 128 | 91 | 818 | 525 |
| a map of three keys | 136 | 111 | 960 | 642 |

Whole programs, their start included: `sum-of-rows-lists` takes 0.44 of the cycles it took, `items-ints` 0.81, `chars-texts` 0.90, `bench/compute`'s `nbody` 0.85 and `csv` 0.96. Of a long list the beginning is nothing: Bounce walks 100 balls at a time and takes what it took.

**A walk of objects in a loop that writes to another list** (section 4), as it ships:

| objects | cycles before | cycles now | instructions before | instructions now |
|---:|---:|---:|---:|---:|
| 0 | 44 | 6 | 296 | 56 |
| 1 | 54 | 11 | 367 | 84 |
| 5 | 92 | 34 | 635 | 196 |
| 50 | 551 | 314 | 3,650 | 1,456 |

A script that finds its ways through a graph walks a thousand short lists in each pass, and what is in them seldom lies in the first cache. It takes 0.85 of its instructions and 0.86 of its cycles. The loops of 44 programs that are measured copy 5,187 lists where they copied 8,190. What's left are long lists, or loops that write to what they find in a map or call a method of one.

## What was considered

- **To copy the list in machine code** where a loop writes to one. `list.copy()` is a block and a holder more for each item, whoever does it.
- **To begin any loop with the list itself, and copy it where the body ends.** Machine code can tell more writes apart than the bytecode's rule does: one to a list that a turn has just found. But then each of a body's ways out has to know whether it's inside such a loop. The loops of the programs that are measured don't need it.

## How it's held

- `runs/walked.rs`: such a loop asks the runtime for nothing, whatever the list's length and whether its kind is known; the list that nobody else has any more is there until the end and goes then; a body that ends in the middle leaves the list itself in the register, held; a text is the runtime's, and what it made of it is let go of.
- `walked.rs`: that a module is read as the rule wants it. The rule itself is tested where it's written.
- `tests/corpus/walk/a-loop-that-writes-elsewhere.cig`: loops that write to another list or to their own, by either name, by a parameter, on their way out and behind an error; a list whose last holder lets go of it in the loop, and one that holds itself; methods that a map has under a list's names.
- `tests/corpus/walk/a-list-that-is-walked.cig`: every way to write to a list while it's walked, to let go of it, and to end its loop by an error. It runs on a heap that ends the process where a freed block is touched, too.
- **Planted mistakes:** ten, one at a time. Four count something that may write to a list as harmless: an item that is written, a method, a call of a value, a builtin that calls what it's given. Two don't look for whoever comes into a loop from the side, by a jump or an error. The other four are about who holds the list. Eight are seen by tests or by what a script prints.
  - One is seen by its steps alone: the list counts as lent for good, so nobody holds it when its name goes. Before anything's last holder goes, whatever is lent is held once more ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)), so the body leaves there and nothing breaks.
  - One is seen by nothing, for the same reason: that what lay in the loop's place may have been lent to another register.

- **And for section 4,** six mistakes were planted. The script sees four of them, and the generator's tests the first as well: nobody asks whether it's the list that is walked, nor whether a map has methods of its own; the runtime isn't given what a call in place was lent; and a call in place looks into its caller's registers. Two come to nothing. Who looks for a lent argument in the call's own register finds one that nobody reads, and has the runtime begin the loop. The check that sends it there is a net: no program here came out otherwise without it.

## What would undo it

A bytecode that says of a loop that it needs no copy. Then nobody has to find it out.
