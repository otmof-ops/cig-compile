<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0036: Machine code fills what the runtime makes

**Status:** accepted and built, 2026-12-28 (cig-script#388, S5: experiment E16, its first step).

- Related: [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (who holds what), [0032](0032-a-map-has-the-shape-of-the-literal-that-made-it.md) (a literal's shape)

## Context

`{x: a, y: b, z: c}`, made and dropped, took machine code 770 instructions, and 15% of them were the heap's. The rest was the way there and back. Machine code had the three values in registers. It wrote them to the VM's frame and asked the runtime to run the instruction. The runtime looked up which function had asked, read the instruction, read the values out of the frame, counted them and put them into a new map. And machine code read them out of that again for the first `o.x`.

Letting go went the same way. The last holder of a value is the runtime's to take away, and it was told a register's number. So it had to find the frame of whoever asked, though all it did was free some memory.

In four of the twelve programs of Are We Fast Yet, 35 to 50% of all cycles went into this.

## The decision

### 1. The runtime gives a block, and machine code fills it

The runtime does what only it can: a new list or map with nothing in it and room for so many values (cig-native's `new_map` and `new_list`, interface 14). Machine code counts the values, asks for the block, and writes each value, then how many there are, and for a map its shape. Nothing else is asked of the runtime in between. Then the block goes to its register's place, which is its one holder.

That's for literals of up to 32 values, which is as many keys as a map with a shape has, and for `[]` and `{}`. A larger one is the runtime's.

### 2. The first map of a literal is the runtime's

A shape gets its number while the program runs, and a literal's place in the code keeps the one that its maps have. Machine code reads it there each time. Where there is none yet, the runtime makes the map as before, which is how the place learns it.

There are 65,536 shapes and no more, and no more than 1,024 different keys go on from one of them. A literal that runs for the first time when either is used up gets none, and its maps are the runtime's each time. Nobody says where in such a map a value lies, so the body leaves behind it, as where a guess failed, and is given up if that goes on.

### 3. What was put there is known

The picture has the new map with everything about it: the literal it is of, where its values lie, and what each field holds. So `o.x` behind a literal reads nothing, and a field that the code writes lies at a distance it knows, until somebody else may have changed the map.

**A loop may give the map one more key,** and in the turns behind that it has another shape. A loop's beginning that went on knowing it for one of its literal's would be left in each of them. So the analysis of the program says of every instruction that puts a value into a map whether it may add a key to a literal's: by the name, and by whose maps may come there. A loop that has such an instruction knows no more of the map than where its values lie. It knows all of a map that it only writes to, and of one beside it that gets the key.

An instruction in front of a loop ends that knowledge in the same way. The run that got the key goes on aside, where nothing is known of any map, so the way behind the instruction is one that no run takes. But the loop's beginning is made from what its ways know, and that one said the literal's shape.

### 4. What nobody reads again gives its own holder

A value that goes into a list or a map had one holder more from then on, and one less when its register was used again. Where nobody reads the register again, its place gives the holder it was, and is empty. So it is for the parts of a literal, for what is pushed, and for what is written to a field or an item.

### 5. Letting go needs no frame

`let_go(n, at)` lets go of the `n` values that lie one behind the other from an address on. What lies there says of what kind it is, so nothing else has to be told. A frame's registers are such places. A field's old value goes by way of the context, once the new one lies in the field: the old one may be the last holder of the very map.

**What was lent from inside of it has a holder first.** `y = o.w` only lends `y` what the field holds. When `o` gets another value, the old map may go, and with it all that nobody else held. So a register that is lent something from inside of a list or a map knows which one it came out of, as long as that lies in a register's place. Before that one goes from there, whoever came out of it and is read again counts its value. Nobody else does.

Where something goes in code that seldom runs, everything that is lent has a holder more meanwhile, and gives it back behind that. One question for all of them asks whether that was anybody's last. The body leaves then, and each register counts what it is lent on the way out, before anything else goes.

The call is an ordinary one where a loop's next turn most often lets go of what this one made: when a register or a field gets something the body has just made, and when a call through a value returns. Elsewhere it goes through the keeper of [0014](0014-a-seldom-call-keeps-the-registers.md), which is slower and less code.

None of the three helpers makes the runtime stand up a frame, since none of them looks at one. So a closure that ends with the call it runs in costs no more than any other value, and the caller needn't hold it meanwhile, as it did under [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md).

### 6. A list of one thing is made longer where it lies

`[null].repeat(n)` is how a script makes a list of `n` places. That was two lists: one of one thing, and the one that `repeat` made of it. The first was gone right behind it. Where the register that `repeat` is called on holds the list itself, the runtime makes that very list longer (cig-native's `repeated`, interface 15). Each thing in it has a holder more for every time that it's there, and no other list is made.

Whether anybody else has the list too is the runtime's to see, by its count. It says no to that, to an `n` under one, and to more values than a program may make at once, and changes nothing then. The runtime runs the instruction as before, so an error has its words and its line.

The list may lie somewhere else after it, as with C's `realloc`. So whoever was lent something from inside of it has a holder first, as in section 5.

Where the program says `n` right behind the literal, the list gets the room at once.

**And where `n` is worked out it does so too** (1 January 2027). `[0].repeat(k + i % 7)` made its list first and then the count. So the list had room for one, and was made a second time for the others: three quarters of what Storage makes. Now cig works the count out first where the list's one thing is a constant, since nobody can see which came first (cig-script's changelog, "`[0].repeat(n)` works its count out first"). And machine code takes the count from wherever it is: a number written down, a register that has a whole number, or one that has just got one from another. The runtime gives room for up to 1,024 at once that way. For more it makes the list longer, as before: a count that a program worked out wrong shouldn't take memory before anybody has asked whether it may. A loop that makes rows of a computed length takes 0.79 of its cycles, and Storage 0.97, with 0.86 of its instructions.

Storage of Are We Fast Yet makes 5,461 such lists in a turn, and takes 0.64 of the cycles it took. Sieve makes one of 5,000 and takes 0.73.

### 7. A text is made longer where it lies

(Since 2026-12-30.) `s += c` makes a text longer that only `s` holds, as the runtime has it (cig-script's decision 0033, point 8): nobody can tell then that it isn't a new one. Machine code does that where the bytes go into what is left of the block.

- **How long a block is hangs on its text's length.** All blocks are a multiple of sixteen bytes long, and a text's bytes begin at such a place. So up to the next multiple of sixteen there's room, whatever the size. That's one question: how many bytes the block has behind the text, against how many come. Where there are more, or the text ends on such a place, it's the runtime's, which knows the larger steps of larger blocks.
- **What is written is what is there,** and no byte more: a character by its byte, a text of the program as numbers in the code, and any other in two parts that may go over the middle twice.
- **One holder is asked for each time.** Whoever was lent the text from the variable gets a holder of its own in front of that, and then the runtime makes a new text, as it has to.
- **In a loop that puts something behind a text the text is always at home,** at its head and wherever ways come together in it: the register's place has to hold it for this. (Nothing else that a turn writes is, since each turn would have to store it. With the head alone, a turn that had gone two ways stored the text at its end, with a holder more and one less, and first gave a holder to whatever might have hung on the old one.) **A way that brings another text puts it there, and the one that lay there goes** (amended 2026-12-31). Somebody may have been lent just that one, on all of the ways: `s += u; last = s; if len(s) > 60 { s = v }`. On this way `last` has a holder of its own from there on, in its own place. So the picture behind the ways has it at home, and each way puts it there. It had it as lent, and took its place for one that has nothing: what lay there went, and `last` was read again.

A character whose byte is known takes 13 instructions, and a text that nobody knows some 40. A request took 90 for making the frame whole alone. A script that reads a table takes 0.67 of its instructions and 0.7 of the cycles, and a loop of `s += "x"` 0.54 and 0.9.

### 8. A list's last item goes to whoever asks for it

(Since 2026-12-30.) `xs.pop()` is a length that is one less, and a value that moves with the holder that it had in the list. So nothing is counted. Whoever was lent an item of that list holds it from there on, since the variable's place may let go of it first. A list of nothing gives null. A map may have a function under that name, and is no list.

### 9. A push without room asks for room and nothing else

(Since 2026-12-31.) `xs.push(v)` puts the item there by itself where the list has room. Where it had none the whole instruction was the runtime's: a frame made whole, the method looked for by its name, the push, and behind it the second version of the code to the loop's next turn. That was some 330 instructions, each time that a list got longer than its room.

Now the body asks for room for one item (`make_room`, `cig-native`'s interface 18), is told where the items lie from then on, and goes on as if there had been room. How much there will be is the runtime's to say, as for any list that grows. Nothing else in the code changes by it: no register is written home, and no second version begins there. Any other list that the body knows may be this one by another name, so what it knew of those ends there, as it does behind every push.

Both halves as they ship, before and with this: a list that gets nine numbers one by one takes 0.62 of the instructions and 0.61 of the cycles, one that gets twenty lists of one number 0.83 and 0.79. Their machine code is 0.90 and 0.86 as long.

### 10. A function is made out of what it captures

(Since 31 December 2026.) `pack(e) => e == wanted` makes a function over `wanted`. Machine code had the runtime run that instruction, and the runtime looked for what is captured in the registers of a frame. So it first had to stand up every call that machine code had made since somebody last looked. `havlak` of Are We Fast Yet makes 2.5 million functions in a run, one for nearly each look into a set. Standing up frames for that took 29% of its instructions, and making the functions another 17%.

Now the body lays down what the function captures, side by side, and the runtime makes the function from that (cig-native's `new_function`, interface 19). Nothing is written to the frame, nothing else is asked, and all that the picture knows stays known.

- **All of it is lent.** The runtime counts the function as one holder more of each. It makes every function by the same code, whoever asks, so a map counts the functions that captured it as ever, and the search for rings knows them (cig-script's decision 0027).
- **A shared variable is laid down as the register that it's in.** That register carries its cell, and the runtime takes the cell from there. So nobody has to ask where the cell's value lies, and it's the right cell where each turn of a loop has another one. A function that calls itself captures its own variable, which is such a one.
- **The body doesn't write what a closure's block has of a shared variable,** though it reads that at other places. A value and a shared variable are told apart there by a tag, and which one a shared variable has is Rust's to choose. The runtime promises only that it is none of a value's (`block::SHARED` "or more"). That's enough to read one, and not enough to write one: the first form did, and the first program with a shared variable crashed.
- **What a register is only lent is held meanwhile, where that isn't certain.** (Since 1 January 2027.) A new function may be the one at which the runtime looks for others that hold themselves. It goes by how many hold something, and knows of no register that is lent it. Mostly that hangs on what the place of another register holds. But take `p = tree.to[0]`, where nobody reads the tree again and a function of the tree has it as well. The place that had it may get something else: a call in place has its arguments there when the runtime does one of its instructions. The body sees then that the tree has a holder left, and nobody gives one to `p`. That holder was the tree itself. So a look let go of both while `p` was still read. Now whatever isn't known to hang on a register that is read again, on a captured variable or on whoever called has a holder more for as long as the runtime takes, and the body leaves if that was the last. What a value hangs on is what it was read out of on the way here, and only as long as nothing may have gone from such a place. The first form kept that once for the whole body, by the value. In `if rare { keep[0] = p; snuff keep[0].n }` the same value is read out of `keep` as well, so `p` passed for held by `keep` on the other way too, where it had only the tree. The picture has it now, with the last sixteen that were read, and keeps what all the ways agree on where they come together.
- **The other questions about what a value was read out of go by the picture, too:** whether a register's value goes along when a field or an item gets something else, and who holds it when another value moves. A wrong answer there did no harm, for they only say who gets a holder early. Where something goes for good, every register that is lent anything has a holder more meanwhile, whatever the picture says of it (section 5). Two builds of the suite hold that to a heap that fences what is freed: in one all of them say no each time, in the other yes (`DIFF_BODIES=held-late,held-early`).
- **It goes for up to four variables.** The context has eight words in which a body may hand something over, and each variable takes two. A function over more is made from the frame, as before, and so is one over a variable that the function around it captured itself.
- **In a call in place it's the call's own registers** that are laid down. No frame of the call is made for it, where that was needed for each function before.

Both halves as they ship, before and with this, in cycles of one turn (`x86-64`, one fast core, seven runs of each by turns):

| | before | now | |
|---|---:|---:|---:|
| an object with two functions, made, used and let go of (`class`) | 479 | 291 | 0.61 |
| one with one function | 622 | 335 | 0.54 |
| a list of two that have one each | 1,319 | 729 | 0.55 |
| two that know each other | 2,591 | 1,891 | 0.73 |
| one that's gone while its function is kept | 1,099 | 326 | 0.30 |
| one of 100,000 that all stay | 2,525 | 2,297 | 0.91 |
| a function over a map, for one call | 370 | 292 | 0.79 |
| a function over a number, for one call | 327 | 271 | 0.83 |
| `havlak`, a turn of its search | 561,800 | 362,900 | 0.65 |

`havlak` at the size that Are We Fast Yet names takes 0.77 of its cycles and 0.70 of its instructions as a whole. The other eleven ports and the everyday programs take the same instructions as before, to 0.04%. A function that got no body because it makes one gets one now: `sort` has 21 KB of machine code where it had 18, `havlak` 1.05 of what it had.

## What it gives

In builds as they ship, beside the version before (0035), ten rounds on one performance core of a hybrid x86-64 processor, each number the median of the pairs' ratios with its 95% interval. It is this decision, [0032](0032-a-map-has-the-shape-of-the-literal-that-made-it.md) and [0033](0033-nobody-borrows-while-machine-code-runs.md) together, with the pinned cig:

| programs | user cycles |
|---|---:|
| Are We Fast Yet (12) | **0.816** (0.812 to 0.823) |
| small ones that only make things (20) | **0.636** (0.628 to 0.639) |
| `bench/systems` (17) | 0.896 (0.890 to 0.906) |
| cig-script's `bench/compute` (25) | 0.907 (0.901 to 0.918) |
| maps of more than 32 keys, and keys that aren't there (10) | 0.888 (0.882 to 0.895) |
| a `try` in each turn, errors caught (9) | 0.742 (0.740 to 0.748) |

- **By itself:** CD 0.64, Queens 0.70, Havlak 0.76, Bounce 0.78, Permute 0.79, Json 0.80, Towers 0.84, List 0.87, Storage 0.87; binary trees 0.41, the ray tracer 0.61. A loop that makes a map or a list of three to twenty values in each turn takes 0.29 to 0.46.
- **The machine code** of seven of the ports is 0.58 of what it was.
- **One program of 93 takes more than 1.03:** `dispatch`, 1.05 (1.02 to 1.09), which reads a map by a text that the code doesn't say. It takes eight instructions more a turn of 460, in the runtime.
- What `try` and errors gain is the runtime's (cig-script #424), and so is part of what the small programs do, since cig starts in 0.69 of the cycles (#422).

## What was considered

- **Handing over the tag and the block** of what is let go of. The places are 28 bytes of code each where that took 41, and one call can clear a run of registers. The machine code of seven ports is 0.72 to 0.93 of what it was, and was 1.00 to 1.12 of it that way.
- **The keeper everywhere, or nowhere.** With it everywhere a loop that makes a closure and calls it took 1.03 of its cycles, and takes 0.87 now. One that puts a new object in a field takes 0.79 of what it took that way. But with an ordinary call wherever a field is written, the port of Towers took 1.03 of its cycles, though it never makes that call. And with one for each register that is written over, the ports' code grew by 1 to 7%, and none of them took fewer instructions.
- **At most eight values.** With 32, a literal of 20 fields takes 0.52 of the instructions that the runtime's way took, and no program's code grew.
- **One call for a function's leftover registers,** where a function begins. It saves another 5 to 13% of the code. But such a value mostly has another holder, and counting it down in place is quicker: the port of List took 1.08 to 1.17 of its instructions with the call.
- **A holder for whoever is lent something, one register after the other.** Before a call each value goes to its place, and each time something older may go from there. With all of them counted first nothing is lent meanwhile, and nobody has to be asked behind it: the port of List takes 0.91 of the cycles and 0.75 of the code that it took with one after the other.
- **Filling a repeated list in machine code.** How many values a program may make at once is the runtime's to know, so it's called in any case. A loop there is one for all bodies, and ten values take less than a call.
- **Making no list at the literal,** only at the `repeat`. It would save one move of the items where `n` is worked out in between. But every way out of the body in between would have to make it. (Working `n` out first, in cig, does the same for a list of one constant, and there's nothing in between then.)
- **Leaving the body at the first map of a literal.** 1 to 2% less code, for a way out that each literal takes once, though nothing in the body is wrong.
- **Remembering a list's items** as the picture remembers a map's fields. It changed no byte in seven ports. cig Flint knows already what was stored at an address, where one way leads there. Behind a map literal two ways come together, and there it doesn't.

## How it's held

- `tests/corpus/walk/what-is-made-in-place.cig`: literals of every size up to 10 and of 32 and 33, with values of every kind, read, written, grown, nested, kept and thrown away. `into-itself.cig`: lists and maps that are put into themselves, and very deep ones that go at once. `more-shapes-than-there-are.cig`: literals that get no shape. `what-a-place-lets-go-of.cig`: what goes from a field, an item, a variable or a register when it gets another value, where that was the last holder of what is read next, of the new value, or of the very map it goes from.
- **Steps.** A body that leaves in every turn of a loop, because it expects what is never so, prints what it should and is only slow. So three scripts are held by the steps that machine code counts of them (`tests/steps.rs`): `a-key-more-and-a-loop.cig`, `lent-by-what-goes.cig` and `asked-on-one-way.cig`, whose functions run some thousand turns each.
- An audited build holds each new block to what the picture says of it, right behind the literal: how many values, room for them, one holder, nobody in it, and what each field and each item is.
- **Planted mistakes:** 30, one at a time, and 28 are seen. They are a value not counted or counted twice, one item too many or one place too far, another shape or none, an old value that stays or goes too early, a field remembered as its neighbor, a map that got no shape taken for one that has the literal's, a register read after its holder went. Another output shows them, or a crash, or values left behind, or a build that audits itself, or the steps.
  - Six were seen by nothing at first. The rules about who holds what are always in time, so nothing ever fell into the net under them. Two functions need the net now: one with a map under two names, and one with more links than are remembered. Two more hold a rule each.
  - One led to a fault of the rules themselves: `v = s.head.value`, `s.head = s.head.next` and then `v` left the body in every turn of a loop.
  - Two are still seen by nothing. Nobody holds what lies above a push, and since values stay in their places nothing depends on that any more. And two ways out share their code only where both have counted the same: no program here has two that haven't.
- `tests/corpus/walk/one-thing-so-many-times.cig`: lists of numbers, texts, maps that all of them share and of themselves, `n` written down and worked out by what changes the thing, by what makes others, and by an error. In the generator's tests the runtime gives a repeated list another address each time.
- In cig-script, a test fills blocks as machine code does and holds them to the runtime's own: equal, held once, the same after a key more and one less, and nothing left behind.

## What would undo it

A heap that costs so little that the call for a block is most of what is left. Then the next step is to make no block at all: of an object that never leaves its function, the picture has every field already.
