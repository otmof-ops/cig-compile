<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0032: A map has the shape of the literal that made it

**Status:** accepted and built, 2026-12-28 (cig-script#388, S5: experiment E18, ideas I136 and I145).

## Context

A field is found by the map's shape. Each place in the code that reads one keeps the last shape it met and how far the field lay from the map's first value. So machine code asks at every such place: is this the shape you know, and how far is it? That's five instructions a field, after six for the map itself (nobody reads or changes it just now, it has a shape, where its values lie).

Beside Node we ran 3.9 times the instructions in five programs of Are We Fast Yet, and these questions were 10 to 19% of ours. Node asks an object for its hidden class once. Then each field lies at a distance that stands in the code.

We can't write a shape into the code: a shape gets its number while the program runs. But a map literal has a place in the code, and that place keeps the shape its maps get, from the first one on.

## The decision

### 1. The analysis goes by the place that makes a list or a map

[0029](0029-the-plan-follows-functions.md) follows functions to the calls that may find them, and since [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) the kinds of values go the same roads. To both, all lists were one list, and all maps one map in which each name was a place. Now each `[...]` and each `{...}` in the code is one of its own, with its own items or fields. A place holds the literals whose maps may be there, up to four. Past that, or where a map comes from elsewhere (`json.parse`, a library function), it says nothing.

So for a field instruction it often knows the one literal that made the map. A literal whose maps are given a key it hasn't got, or lose one, is out: they have other shapes later.

It sharpens the older answers too. A list of numbers beside a list of texts has numbers in it. A method called on one object reaches that object's function.

**Of what the program has from elsewhere nobody knows what is in it.** `m = json.parse(...)` may have the same names as the program's own literals, and other things under them. While all lists were one list, that seldom did harm: with a text in one of them nothing was said of any. With the program's own four lists of whole numbers under `l`, `m.l[0]` was taken for a whole number, and a body that met 1.5 there in every turn was given up. So what comes out of a value that may be from elsewhere is anything.

### 2. A literal's shape is read once, where the body is entered

It lies in a register or in the body's own frame from there on. If the literal has made nothing yet, it's a number that no map has, not even one without a shape. Then the body leaves at the first such map, and finds the shape when it is entered again.

**Amended 2026-12-31: literals with the same keys are one to a field** (otmof-ops/cig-script#388). A program often makes its records in more places than one: `push(heap, {place: 0, distance: 0})` in front of a loop, and `push(heap, {place: to, distance: n})` in it. What came out of `heap` was of either, so each field asked its own place in the code for a shape and a distance, five times in a turn of the heap's loop. But a shape is the keys in their order, and both have the same one. So the first of such literals stands for all of them, as long as nobody gives any of their maps another key, and there are no more than 16.

They count as one, too. A place in the analysis knows the maps of four shapes at the most, and behind that it says "any map". It used to count literals, and the five bodies of `nbody` in `bench/compute` are five literals, one below the other. That script takes 0.60 of the instructions and 0.70 of the cycles, and half of the machine code.

The first one may be the one that never ran. Then the body looks at the others' places where it's entered, and puts what it finds into the first one's, as if that had run. And the first map that a body makes of a literal itself says its shape to the fields behind it: before, a body that is entered once and runs long left at the first of them. A script that finds its ways through a graph with a heap takes 0.94 of the instructions and 0.91 of the cycles.

### 3. A map is asked once, and its fields lie at known distances

Has it the literal's shape? (Whether somebody is changing it isn't asked any more: [0033](0033-nobody-borrows-while-machine-code-runs.md).) After that, field `n` of the literal is `n` entries behind the first, for reads, writes and calls of a function that lies there. The picture remembers it with everything else it knows of the map: as long as nobody may have changed it, and all through a loop that changes nothing.

Where a loop has another one inside, the picture may have lost a field behind the inner one that the outer one goes on knowing. It's looked for once more there, and the literal says where it is. A place in the code can't: an instruction that goes by a literal keeps nothing at its own. A body that asked one all the same left in every turn, and the port of NBody took 3.7 times its instructions.

### 4. Another shape leaves the body

It counts as a guess that failed, so a body that is wrong about it in every turn is given up. The first version went on in the block's second version instead, as it does for a value of another kind. That was no quicker, and the code of the five programs grew by up to 1.9 times. Leaving makes it a fifth smaller than before.

So a body whose literal is never the right one has no machine code after some calls. That was Havlak's fate at first: its dictionaries are made by `CLASS.merge({...})`, and the analysis took what `merge` gives for the map it's called on. What it gives holds both maps now. The output had been right all along, so nothing but a count could see it. The new test `tests/steps.rs` holds how many of a run's steps machine code counts, for 37 whole programs.

### 5. The runtime says where every function's places are

A constructor that runs once has no machine code, and nobody had told machine code where its places in the code lie. Now the runtime does when it loads a function (interface 13, cig-script's decision 0034).

## What it gives

Alone, when it was built, in quick builds beside the version of that day: Queens 0.83 of the cycles, Permute 0.85, Towers and List 0.92, Bounce 0.94. The instructions fell by as much, and the machine code was 0.70 to 0.99 of what it was: Json's two fifths shorter, CD's a fifth. One literal is known at every field instruction of List, Towers, Permute and Queens, at two thirds of Havlak's, and at 39% of Json's.

With 0033 and [0036](0036-machine-code-fills-what-the-runtime-makes.md), as it ships, the twelve programs of Are We Fast Yet take 0.82 of the cycles. The table is there.

## What was considered

- **One place for all fields of an object,** with the shape and each field's distance, filled at run time. It needs no analysis, and one more load for each field, and somebody who fills it.
- **Numbers for shapes that are known before the program runs.** The loader would make the shapes of all literals in the tree and write them into the code or a table. That saves the read at the beginning of a body. It's more for the runtime to promise, and can come later.
- **Asking the profile.** A run could record which literal's shape a place saw. A program that is compiled ahead has none.

## How it's held

- The same programs, corpora and random families as 0030, whose audited builds hold what is known of a map to memory wherever it's used.
- Tests of the analysis for each way a map may take, and for each way it may get other keys.
- **Random programs by the steps that machine code counts of them,** against the version before. No output shows a body that is given up. The family that mixes maps of several literals and of JSON lost 3% of its steps, a quarter of its programs more than 2%, and one three quarters. With what comes from elsewhere taken for anything it counts 13% more than the version before, and `csv` of `bench/compute` twice as many.
- For literals with the same keys: `runs/alike.rs`, where the one that stands for both has run, or the other one has, or neither, and `tests/corpus/walk/literals-with-the-same-keys.cig`. Three planted mistakes, all seen: a literal whose maps get a key more stands for others, one key in common is enough, and a literal's first map doesn't say its shape to the body that made it.
- Planted mistakes, nine of them. Six are seen. For three of these the analysis had to be wrong as well, since the question at the map is there for that case alone: a map from a literal that lost its first key, read behind another field, behind one of two ways, or at once. Two are choices that can't give a wrong value, since each way into a loop asks for itself. One was the question that 0033 took out.
- **An analysis that lies.** All it says is a guess, so a program made from wrong ones has to do the same. The differential suite makes each script once more from an analysis in which two of three kinds are others and most field instructions are told some other literal that has the name. The first such run found a crash that nothing else had shown: a literal that had made nothing yet and a map of more than 32 keys had the same mark for "no shape", so the one passed for the other's. Audited, it showed functions that got no machine code: two expectations contradicted each other, and the way behind them was made all the same (0030, 6). A test of the generator makes two small functions under 26 lies each, and each has its body every time. Without that rule 10 of the 52 have none.

## What would undo it

Programs in which most objects come through containers that mix more than four kinds. Those are asked place by place, as before.
