<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0057: A list of one kind is read where its numbers lie

**Status:** accepted and built, 2027-01-01 (otmof-ops/cig-script#388)

- Related: cig-script's [0056](https://github.com/otmof-ops/cig-script/blob/main/docs/decisions/0056-a-list-of-numbers-has-them-as-such.md) (a list of one kind has its items as such), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (the picture, and the second versions of blocks), [0032](0032-a-map-has-the-shape-of-the-literal-that-made-it.md) (what is ever put where), [0041](0041-what-was-asked-of-an-item-is-known.md) (items), [0042](0042-a-number-is-taken-for-a-float.md) (a loop that bets on floats), [0045](0045-what-one-operation-wants-from-memory-it-takes-there-itself.md) (words read by an index), [0049](0049-a-loop-stops-where-its-shortest-list-does.md) (a loop that ends with its lists)

## Context

A list had sixteen bytes for each item: what kind it is, and the item. Most lists of a program that works with numbers have one kind, so half of that says the same thing over and over, and machine code asked it over and over: is the index within the list, what kind is the item, and only then the number.

Since cig-script's decision 0056 a list whose items are all whole numbers, all floats or all bools has them as such: eight bytes each, or one for a bool, and nothing in front that says what they are. The list's head says that. It has four lengths, one for each way that items can lie, and at most one of them isn't zero. **So one comparison answers both questions:** if the index is below the length for floats, there is an item and it's a float.

An item of another kind makes it a list of values, and that's for good. Who only reads never changes a list, with the one exception of section 2.

## The decision

### 1. How a list lies is guessed by what is ever put into one

([`reach.rs`](../../crates/cig-codegen/src/reach.rs), `lies`; [`body/walk/objects.rs`](../../crates/cig-codegen/src/body/walk/objects.rs), `form_at`)

For each instruction that looks into a list, puts something into one or asks how long it is, the analysis says what kinds of items are ever put into any list that may come there, wherever the program does that.

| what is put into them | what the instruction expects |
|---|---|
| one kind of number, or bools | numbers of that kind, or bools |
| no number and no bool | values |
| something else from the beginning, as `[null].repeat(n)` has, and anything later | values |
| quotients by a thousand or more, and what is worked out from such, if everybody reckons with them | floats (section 3) |
| numbers of both kinds, or whatever a JSON text has | what the runs came with, if all of those lists lay one way. If not: section 2 |

**It's a guess in each case.** Every access asks the length for the form that it expects, and nobody is believed. A list in another form has none of those.

**What the runs say** is one byte beside each instruction that looks into lists (cig-script's `cig_native::tagset::Lists`): in which of the four ways they lay. One way is an answer. With several nobody can tell what comes next. A `for` has such a byte where it begins and one for its turns, since a recording is a short stretch of a run and seldom sees a long loop begin. Of a list that may be out of data a record is never believed (section 2).

**What is known of a list goes before what anybody expects.** One that somebody in front has made one of values (section 2) has no numbers any more, whatever the runs saw here: nobody makes a list over while a run is recorded. A walk that asked for its numbers all the same would go over nothing.

### 2. Whoever can't tell makes it a list of values, once

([`body/walk/objects.rs`](../../crates/cig-codegen/src/body/walk/objects.rs), `as_values` and `finds_a_value`; [`body/walk/joins.rs`](../../crates/cig-codegen/src/body/walk/joins.rs), `takes_for_values`)

Nobody can tell what is in a list that comes out of a JSON text, or in the ones that a function is given which several others call with lists of different kinds. An instruction that gets such lists is an **open** one. It takes each for a list of values, and if one has its numbers as such the runtime makes it a list of values there (`made_plain`, one of `cig_native::Helpers`).

- **It happens once for each list, and for good.** Nothing makes a list of values one of numbers again.
- **It happens in front of a loop**, for the lists that the loop looks into and leaves in their registers, or in a block's second version, where an index was in no list of values. A push does it where it finds no room.
- **So the code that runs is what it is for a list of values,** with no question more than before there was another form.

**And every list of the program's own that may come to an open instruction is made one of values from the beginning.** Who else reads it could have told what is in it, and would find numbers one day and values the next. So such a reader expects values as well, and so does everybody who shares a list with that one. The analysis goes along the roads that lists take, from each open instruction back to where they're made, and from there on to all who read them, until nothing changes.

That gives up something: a list of numbers that is handed to such a function is read as before there were any. In 47 programs 161 places make lists. 40 of them make lists of numbers or bools, and two of those lose them by this.

**A list out of data is one of values from the beginning,** wherever there is machine code. In a program that's compiled by itself nobody knows what will be in it, so it would be made over at first sight. Runs may have said it. But what one text has says little of the next: rows of whole numbers come to the same place as rows of floats and rows with both, and each that had numbers would be made over. With rows of three, under `cig run`, that took 2.75 of the cycles. And where all of them lay alike a program had to go over a list often to gain by it: two loops over whole numbers took 1.19 of the cycles if each text was gone over once, 1.10 with five times and 0.92 with fifty.

**It's that for good once it has memory for values.** A list chooses how its items lie when it gets its first memory. So of an empty one that was looked at nobody knows anything more, as soon as somebody may have put something into it.

**A `for` or a walk of which nothing is recorded does the same** with the list that it goes over, if there were runs. It may have been too short for a recording. If it left instead, for want of values, it would leave in every run, and no record would ever say why.

**And so is one that a builtin gathers** from several places or out of a map: the small lists of `zip`, `enumerate`, `entries` and `chunks`, and what `values` and `flatten` give. `for p in xs.enumerate()` has a new one in each turn, and if `xs` is out of data nobody can tell what is in it. Made over in each turn, such a loop took 1.26 of the cycles that it took before there was another form. Two numbers as such would have been worth nothing to anybody. So the runtime gives values there, whatever they are, and the analysis knows it.

### 3. A quotient by a thousand passes for a float

([`reach.rs`](../../crates/cig-codegen/src/reach.rs), `Does::Part` and `is_moved`; [`body/walk/objects.rs`](../../crates/cig-codegen/src/body/walk/objects.rs), `word_in_either`)

A quotient of two whole numbers is whole where nothing is left. `x / 2` is that every other time, and of `x / n` nobody can say. But `x / 1000` is whole one time in a thousand, if no `x` is likelier than another. So a division by a number in the program's text of a thousand or more counts as a float, and so does whatever is worked out from one. **Every other quotient of two whole numbers may be whole,** and a list that gets one is a list of values from the beginning.

**And that holds only where everybody who reads such a number reckons with it.** There the loop goes by floats anyway ([0042](0042-a-number-is-taken-for-a-float.md)). Whoever puts an item elsewhere, or holds it against another, has to have a way for either kind of number, and gains nothing by a list that is of floats today and of values tomorrow. He is an open one (section 2). What the script itself does outside of its loops, like printing one item, counts for nothing here.

A whole number comes all the same. In a table of 30 by 30 such numbers one row in thirty had one, and was a list of values.

- **Whoever reads looks in both forms.** Machine code that expects floats and finds none looks whether the list has values, and whether this item is a float: then its number lies eight bytes behind its kind, and the code goes on with that place as with any other. An item that is whole goes on in the second version of its block, and in the general version of its loop. Those look among the values first.
- **Whoever puts a whole number in first makes a list of values,** and not one of whole numbers, which nobody expects there.
- **The quotient itself is expected to have something left** where it's by a thousand or more. By anything less machine code goes on with a whole one, and with the other kind aside.
- **The first whole number in a loop is forgiven,** and the code comes back to the loop for floats at the end of that turn. The second one leads to the general version of the loop ([0042](0042-a-number-is-taken-for-a-float.md)), and so does the first if the item beside it is whole too. A loop that writes to the list doesn't forgive: its general version is as good as it was before there were such lists.

**Runs that had nothing but whole ones take the guess back.** Then the next build expects whole numbers of the division, and makes a list of whole numbers. Sizes in blocks are like that, and times in whole seconds.

**A program that's compiled with no runs pays where the guess is wrong.** If all quotients by 1024 come out whole, building a list of them takes 1.10 of the cycles by `push`, 1.22 by `map` and 1.47 by a literal of sixteen. (With something left it takes 0.76, 0.84 and 0.59.) A loop over sixteen such items takes up to 1.09, and 1.37 where half of them are whole and it writes over them.

### 4. What is put into a list goes where it lies

A number over one of its kind is one store. In a second version it goes over a value too, or over a number of its kind, whichever the list has. A list that has neither form is made one of values first, for good. Only a number of another kind than the list's own is the runtime's, by two doors that ask no frame (`append` and `put_over`): the list is one of values from then on.

A push asks whether there is an item and whether there's room behind it. An empty list may have its memory for something else.

Whatever makes some list one of values may have made over any that the picture knows, under another name. That happens on a way that seldom runs. Where variables say how a list lies they say it anew there, and so everybody behind it still knows it.

### 5. Whoever makes a list says how it lies

A literal of numbers of one kind is made as such, and so is an empty list that never gets anything else: that one has room for the first 64 bytes from the beginning. A list that a walk has made (`map`, `filter`) has its items as such at the walk's end, if they are of one kind. All of that only where nobody takes such a list for one of values by section 2.

### 6. A number is read by its index

([`flint/places.rs`](../../crates/cig-codegen/src/flint/places.rs))

An item of eight bytes lies at eight times its index, which both machines work out in the address. Of a value it was twice that, and one instruction more.

### 7. A loop's head asks once whether it has a list at all

([`body/walk/sure.rs`](../../crates/cig-codegen/src/body/walk/sure.rs))

Nobody can say of a parameter that it's a list. But `xs[i] - 2` is an error for everything else, and what a `for` walks is a list by then. So where every turn that goes on does that with a variable which the loop leaves alone, the head asks for its kind, and no turn does. Then the head can keep where the items lie, and how many there are.

### 8. What is added to a number is a number

([`body/walk/arithmetic.rs`](../../crates/cig-codegen/src/body/walk/arithmetic.rs), `mixed`; [`body/walk/joins.rs`](../../crates/cig-codegen/src/body/walk/joins.rs), `has_a_number`)

A number and a text have no sum, nor have a number and a list, a map, a bool or null: that's an error. So `s += x` with an `s` that is a number gives one, whatever `x` is, and nobody has to ask whether the sum owns memory. The error is the runtime's to tell. No code comes together with that way any more, and what the others know stays known behind it. Where the text says that a loop's variable has a number all through it, each way to the head makes sure of that, and no turn thinks of who holds what's in there.

### 9. A float that is only moved goes as a word

([`ir.rs`](../../crates/cig-codegen/src/ir.rs), `sends_words`)

A value that was stored a moment ago comes back from the processor's own buffer. Through a float register that takes five cycles longer than through one for words: neighbors that change places in a list of floats took 8.1 cycles an item, and in one of whole numbers 3.1. So a float that is read only to be stored elsewhere goes through a register for words.

**Whether the sum is taken for a float** ([0042](0042-a-number-is-taken-for-a-float.md)) goes by the floats that the program is seen to work out. One that comes to `x` with texts, or with whatever there is, is no reason: it's as rare there as they are. A loop that reads the digits of a number out of a text would have had a second version for floats.

### 10. What can't be has no second version

([`body/walk/objects.rs`](../../crates/cig-codegen/src/body/walk/objects.rs), `next_item`, `index_in` and `index_in_any`; [`body/walk/joins.rs`](../../crates/cig-codegen/src/body/walk/joins.rs), `goes_over`; [`body/walk/walks.rs`](../../crates/cig-codegen/src/body/walk/walks.rs), `is_no_walk`)

Nobody is believed, so something has to happen wherever a list lies another way than expected. A second version of the block is right for what comes now and then. But it goes on up to the next loop or the end of its own, since the first version knows things there that it doesn't. So one question where a `for` takes its next item was a second version of the whole loop, in every loop, and most of them for a list that can't lie otherwise.

| where a list lies another way | what happens |
|---|---|
| a `for` over a list of which the text says how it lies | it's asked in front of the loop, once. If it isn't so the body leaves, and that counts as a guess that failed |
| `map` and `filter` | they're asked in front of the walk, once. If it isn't so the call itself is made, or the body leaves |
| `xs[0]` or `xs[-1]`, where the text says how `xs` lies | the body leaves, as it does where there is no such item |
| the same where nobody can tell, with no loop around it | the list is made one of values on the way out. Who comes with it again finds the item |
| all the others | the second version goes on with it (section 2) |

**No turn of a `for` asks for it.** Nothing in such a loop writes to the list, or else the loop goes over a copy, which the runtime makes in the list's own form. So the loop is what it was before there was another form.

**But whoever reads a list may make it one of values** (section 2), and a loop may call somebody who does. So the walk knows of each loop that its list lies as expected, and forgets it where such a reader may have run ([`body/walk/picture.rs`](../../crates/cig-codegen/src/body/walk/picture.rs), `Over`). A turn that comes back without it asks again. Nobody has to in these cases:

- The list has values. Those stay.
- The loop has its own copy.
- No such reader is in the program. Of a list that the text says all of there's none, but for places that no run has come to: a program that's compiled without runs has none of those either. A list out of data may come to anybody who can't tell.

`map` and `filter` have no way out between two items. There every item asks if the function may run such a reader, or is one.

In a second version a list of one kind is read as it is in the first. Looking for its items in two forms there, and asking the runtime behind those, took 127 KB of cig-orchestrator's machine code and a seventh of `table`'s.

SIZES

## How it is held

- **`runs/flat.rs`:** lists of quotients that lie as floats or as values, read, written, pushed to, popped, walked and measured; by the text and where nobody can say. How often the runtime is asked is counted, and so is that a list which nobody expects is made one of values once and not twice. Runs with whole quotients take the guess back. A list of numbers that is read outside of a loop is made one of values on the way out, and a `for` leaves with one that lies another way than the text says. So does one whose list is made one of values by whoever it calls, in the middle. Lists of each kind and of several, with values of each kind put into them, under indexes from both ends: everything has as many holders behind it as before.
- `runs/limits.rs`, `runs/stays.rs` and `runs/growing.rs`: a loop still ends with its lists, a push asks for room once, and a number of either kind in a field comes to a loop without ending it.
- `reach.rs`: how a list lies by what is in it and by who makes it, which floats are a reason to expect one, and what the text says of a number that comes out of a function which lost a way in. `flint/fold.rs`: that random functions have floats which go as words.
- **`tests/corpus/walk`:** `a-list-of-one-kind`, `numbers-that-a-function-holds`, `a-list-that-nobody-can-tell-about` (24 loops over lists of every kind, out of a text and made by the program), `a-list-of-quotients`, `quotients-that-are-moved` and `quotients-that-come-out-whole`.
- **Random programs** (`DIFF_FLAT_RANDOM`): lists are read and written in loops under all kinds of indexes, get longer, run empty and are chosen anew, and have two names, one of which gets the item that makes it another list. In half of them everything has one kind for all that anybody can tell, and in some of those one list gets something else. A third has lists out of a JSON text. Some do nothing with quotients but to reckon with them. Builtins make small lists of all of these in each turn, and `map` and `filter` go over them with functions that write to one. While a list is walked somebody reads it, in place or in a function that is too long for that.
- **Random functions** (`ir/random.rs`, `sent`): two floats go to one another's place, and now and then somebody reckons with one, wants its bits or has it in a variable.
- **A profile that lies** says of lists that they lay in a way that no run met, and an analysis that lies says so of what the text shows. **And one without a third of its sites** (`DIFF_PROFILE=part`) has readers that can't tell beside loops that go by the runs, so lists are made over while somebody walks them.
- **An audited build** asks of each list that the picture knows whether it lies so still, of each item whether it's within its list and what it holds, and of each number whether it's one.
- **Planted mistakes:** MISTAKES

## What it gives

GIVES

## What was considered

- **To look at each list where it is.** Machine code would ask for the values first and then for the numbers, or the other way round, and go on with a number of unknown kind. For a sum over a list that is ten instructions more. For what programs do with a list out of a JSON text it was more than that: beside the compiler without another form, 24 loops of everyday kinds took these cycles.

  | | looked at where it is | made a list of values once |
  |---|---:|---:|
  | crossing out in a sieve | 13.0 | 0.98 |
  | counting the bools that are true | 5.4 | 1.00 |
  | turning a list round | 2.2 | 0.94 |
  | `xs.map(…)`, `xs.filter(…)` | 2.0, 1.8 | 1.00, 0.99 |
  | neighbors that change places, putting into order | 1.6, 1.6 | 0.99, 1.00 |
  | `xs[i] += 1` | 1.5 | 0.92 |
  | numbers above a limit to a new list | 1.3 | 0.99 |
  | the other fifteen | 0.79 to 1.16 | 0.93 to 1.03 |

- **A second version wherever a list may lie another way,** as there is one for a value of another kind. It had 1.11 of the machine code over 184 programs and 1.18 in cig-orchestrator, whose build took a tenth longer, and no program was faster for it. Counted by who goes there first, 288 loops of that one had a second version for a `for` that can't meet such a list.
- **A loop that is there twice,** once for values and once for numbers of either kind, chosen in front by the list's own word. That made the plain sums as fast as before, for twice the code, and would have needed each of the shapes above for itself: a loop that writes, one with two lists, a walk that makes another list.
- **To make a list of values one of numbers again** where somebody expects that. Two who differ would make the same list over by turns, in every turn of the loop around them.
- **To make an int a float where a list of floats gets one.** It would show: `[1, 2.5]` prints `[1, 2.5]`, and `1.0` is another text.
- **To ask in front of a loop and never again,** since nothing in there writes to the list. Whoever reads it may make it one of values. With a profile that was a loop which ended early, or read numbers out of memory that had values by then.
- **To trust what the analysis says of a list with one kind,** and to ask nothing. An access has to ask for the index anyway, and both questions are one.

## What would undo it

Lists that say in the bytecode what they have.
