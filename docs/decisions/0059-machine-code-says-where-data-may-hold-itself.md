<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0059: Machine code says where data may hold itself

**Status:** accepted and built, 2027-01-01 (otmof-ops/cig-script#388, otmof-ops/cig-script#408)

- Related: cig-script's decision 0050 (what holds itself goes when nobody can ask for it), [0036](0036-machine-code-fills-what-the-runtime-makes.md) (what nobody reads again gives its own holder), [0038](0038-what-a-call-is-given-is-lent.md) (what a call is given is lent), [0054](0054-a-value-that-moves-takes-its-holder-along.md) (a value that moves takes its holder along)

## Context

A tree whose nodes name their parent never loses its last holder. The runtime finds such things: it writes down whoever may have closed a ring when something is put into a list or a map, and looks from time to time which of them nobody else has. Machine code puts things into lists and maps by itself, and nobody hears of it. So it has to say so, and a program without any ring shouldn't pay for that.

## The decision

([`reach/rings.rs`](../../crates/cig-codegen/src/reach/rings.rs), [`body/walk/objects.rs`](../../crates/cig-codegen/src/body/walk/objects.rs))

### 1. A store that can't close a ring asks nothing

Most programs put rows into tables, and never a table into a row. The compiler finds out which stores are like that when it reads the program, and makes no question there.

It goes by the place in the code that makes a list or a map. All that one literal makes are one to it. What they have in them is followed from there: through variables, calls, fields and keys, through what functions captured, and through the runtime's own functions. **A store may close a ring only if what goes in can lead back to the receiver,** or to another one that the same place in the code makes. So `piles[to] = disk` asks nothing, since a disk leads to disks and no disk to a pile. `disk.next = top` asks.

Of the 47 programs that are measured here, 39 never come to a question any more. What's left is data that leads to its own kind: a tree, a list of lists, a class for vectors that holds vectors, too. Of the 857 stores in the largest script there is, [cig-orchestrator](https://github.com/otmof-ops/cig-orchestrator) with its 20,000 lines, 606 ask nothing.

It rests on three things:

- **Whatever nobody knows is a maker of its own.** What is coughed goes to it, and what a function of the runtime gets that the compiler doesn't know, with all that lies in there: whoever gets a list may take something out of it, call that if it's a function, and put something else there. And whatever comes from somebody unknown may be any of those. So a list or a map that they have got is one of theirs from then on, wherever else it is. That's also what keeps this small. That script has a table of a thousand lists, which come to eight thousand places. To write down each of them at each place took more than 60 million entries, and it's 380,000 this way.
- **Where nobody can say who made one of the two, the store asks.**
- **A script is one module,** and nobody outside calls its functions. Should one script ever use another one's, then all that a module gives out goes to somebody unknown here.

**If it were wrong a ring would stay until the run is over,** as every ring did before cig-script's 0050, and nothing else would come of it. A receiver that says that it leads nowhere may get something by such a store and go on saying it. That's out of date, and it's right about all that counts: a ring that closes later goes only through stores that may close one, and each of those was asked about.

### 2. Otherwise the two blocks are asked

Each list and each map says of itself where it leads, in two bits of its head: nowhere, it's on the runtime's list, or nobody knows. That's enough to answer most of the time. Behind a store of a list, a map or a function that may close a ring:

- **The receiver is on the list:** nothing comes of it. Three instructions. Whoever is asked for often ends there.
- **Nobody but the body's own register has the receiver:** nobody leads to it. Six instructions, and this comes first where a register's place holds it.
- **The receiver says nothing, and what is stored says anything:** a ring would come by one that is on the list. Eight.
- **The receiver says that it leads nowhere:** it says nothing any more, if nothing counts on that. Otherwise the runtime finds out.

What is left is a call into the runtime, in a block that seldom runs. The most that a store pays where nothing comes of it is eleven instructions, for a receiver that the register's place holds and others have as well: one cycle a turn, in a loop that does nothing else.

### 3. What the body knows by itself costs nothing

- **What was read out of the receiver, and still lies there,** makes no ring at another place of it: each step of a sort or a heap.
- **Of two things that were made here a moment ago** nobody else has either. So a literal in a literal, and a field that is filled right behind, are asked about by nobody. The picture knows them as long as no ways meet and nothing gives anybody else a name for one.
- **A literal of numbers and texts** says at birth that it leads nowhere. So does an object whose class says it, if something counts on that already: a class is a map of functions that captured nothing, and all its objects name it.

### 4. Whoever is being put together has nobody else yet

`node.kids.push(made(n))` makes a tree from its leaves upward, as every parser does. What it gets is large and says nothing of itself, and the runtime would go through some of it at each push. But nobody has `node` but the variable, and nobody the list but `node`. So before the runtime is asked, the body follows the way from a register's place down to the receiver: nobody else has any of them, no function captured one, and each still lies where the next one was read from. A call may have come in between, so that is asked, and not remembered. For the same reason the way begins at whatever the register has now: where a call came in between on one way only, the body has another name for it than when it read the next one out of it.

None of them may be a value that is on its way ([0054](0054-a-value-that-moves-takes-its-holder-along.md)), which lies in one place more than it has holders: `a.kids.push(a)`, where `a` gets something else right behind.

A tree of five thousand nodes that is made that way took 1.57 of the instructions without this, and takes @PLAINUP@. A parser that puts each value into the list of the one around it ([Json](https://github.com/smarr/are-we-fast-yet)) had 400 instructions for each list or record it put away, and takes some thirty for the question.

### 5. What a register is lent is held while the runtime may look

The runtime goes by holders when it looks, and a register that is lent a value is none ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)). Mostly the value hangs on what the place of another register holds, and stays with that. Not always:

- `r = x.v; r.back = x`, and nobody reads `x` again. [0036](0036-machine-code-fills-what-the-runtime-makes.md) lets the register of `x` give its holder to the field. From there on `x` is held by `r` and `r` by `x`, and by nothing else, while `r` is still read.
- `p = tree.to[0]`, where `p.up` is the tree, and the place that had the tree gets something else. The body sees that the tree has holders left, and gives none to `p`. But those are `p` itself and its sisters.

That did no harm as long as nobody looked for such things. So around the call in which the runtime hears of a store, a body holds whatever a register is lent and isn't known to hang on a register that is read again, on a captured variable or on whoever called. It does the same where a function is made (0036, section 10). If that was the last holder, the body leaves and the frame has it. All of this is in code that seldom runs. The fenced heap found both cases, with a look at each store.

While a value is on its way from one place to another both have it, with one holder between them ([0054](0054-a-value-that-moves-takes-its-holder-along.md)). One of the places may be in something that holds itself by then, and that nobody reads again. A look would let go of that, and of the holder that the other place has. So the body says that a value is on its way, and no look comes then. One that's due waits for the next store, or for the clock.

### 6. Every call at which the runtime may look

A look begins where data is put into a list or a map that was there, where a function over a list or a map is made, where a frame ends whose variables functions share, and by the count of steps. So these are the calls of a body in which one may come, and this is who holds what a register is lent for as long as they take:

| the body calls | may a look come? | who holds what a register is lent |
|---|---|---|
| `run`, `quick` and their kind in a call in place, which run what the body doesn't do itself; and every way out of the body. In a call in place the runtime makes a frame for it first, and the functions that nobody had made until then | yes, by any instruction, and where such a function is made | the place of each register that is read again (`Walk::whole`); what a call in place was given has a copy in its own place |
| another body, or `carry`, which runs a call to its end | yes | the place of each register that is read again, unless what it has is held by the place of a register of the function's own, or by whoever called; an argument that nobody holds that way is held by the call (`Walk::hands_over`) |
| `stored` | yes, this is where it's told of data, but not while a value is on its way | the body, where nothing else is certain (`Walk::while_it_looks`) |
| `new_function` | yes, if the function captures a list or a map | the same |
| `builtin`, for one that changes a list or a map | yes, it puts something there | the place of each register that is read again and lent by a field, an item or nobody known, or whose lender isn't certain (`Walk::hold_what_may_go`); such a builtin may also let go of something |
| `builtin`, for any other | no: it puts nothing into what was there, and makes no function | |
| `push`, for the list that a `filter` in place fills | no: its register alone has that list, and the runtime goes by that | |
| `at_key` | no: it finds the place, the body writes there, and tells of it by `stored` | |
| `new_list`, `new_map`, `repeated`, `make_room` | no: they ask for memory | |
| `let_go` | no: a function that goes is struck off the search's list, and that's all | |
| `captured`, `compares`, `copy` | no | |

A shared variable that gets its first list, map or function is written by the runtime, by `quick` or `run`. What a body has the runtime do goes through `Walk::seldom`, `helper`, `helper_of_two` or `helper_of_none`, and `asks_on` where the record of a call is on top that didn't get to its return. A new function of the runtime's that machine code calls has to come into this table, and whatever can put a list or a map somewhere, or make a function, belongs into the upper half.

## What it costs

Programs without a ring, beside the same compiler and runtime without it:

| | instructions | cycles | machine code |
|---|---:|---:|---:|
@CCTABLE@

Three of them still ask, and this is how often, beside the same programs when every store was asked about:

| | every store | now | who leads back |
|---|---:|---:|---|
@ASKSTABLE@

**Towers** asks once a move whether anybody else has the disk. To have that away the compiler would have to prove that disks only ever form chains.

## What else there was

- **To ask nothing until a program has some tens of thousands of lists and maps.** A small program would pay for one word that is always zero. But a ring that was closed before that has nobody on the runtime's list, so it's never found, and neither is whatever hangs from it when it's let go of. In a program that builds one large graph after the other that's all of the first one. To catch up, somebody would have to go through all that the program has at that moment, and the callers' share of that lies in registers that only their own machine code knows.
- **To tell of a list that lies in a variable that nobody else has it,** as long as the function gave it to nobody: `out = []`, and then a loop that fills it. Section 1 has most of those, and what it hasn't is data that leads to its own kind. There its word would have to be kept right all the same, since it's given away later, and that takes three instructions where the question takes five.
- **To let whatever this body made and put nowhere yet get anything without a question,** also where something unknown lies in it: `node = made(key)`, and then `node.parent = p`. Nothing leads to such a one. But its maker is mostly a function in the place of its call, and where that ends the interpreter may come in as well, so the body knows no longer what it was. None of the five programs that ask most took less. (`cd` asks the runtime at that store 171,000 times. The register of the function in place has the new node still, so it has two holders. To take the holder along there would be worth more than this.)
- **To ask whoever holds the receiver in every case,** also where the runtime isn't asked. It answered nothing in any port.
- **A bit for each shape,** whether its objects ever led to anything but their like: cig-script's decision 0050.
- **To give no holder away into something that is only held by way of what goes in.** That was the first mend for section 5, and it covers the first of the two cases alone.
- **To give a register a holder of its own wherever its lender loses one,** also where others have that one still. That's a count up and down on ways that run often, for what only matters when the runtime looks.
- **To remember what each value was read out of last, once for the whole body.** Two of the questions above ask that, and the compiler had it so when this was begun. But a value may be read out of two things, and out of one of them on one way only. Then a body asked about something that has no name on the way it was on, and was refused: 6 of 1,792 builds of random programs that audit themselves. Or it took a value for held by what it isn't in here. It was the same where a function is made, on `main`. What was read out of what goes with its way now ([0036](0036-machine-code-fills-what-the-runtime-makes.md), section 10).
- **To count a value that is on its way for both of its places while the runtime looks,** and to take that back behind it. If the look had let go of one of the places, one too many was taken back: the value lay in the other place with a holder too few. Mostly nobody would have let go of it any more, and where somebody else had it as well it would have gone too early. It takes a look at that very store. An audited build with a look at each one found it.

## How it's held

- **In section 1 a mistake shows nowhere but in what is left at the end.** So two scripts of the corpus close a ring by one store each time, where what goes in has come to it by another way: 68 of them, from what `reduce` begins with to what an error holds (`walk/rings-by-every-way.cig`), and 21 where some map has a function under the name of the method that's called (`walk/rings-by-a-name-that-maps-have.cig`). Each ring is made, let go of and looked for, and the suite counts what stays. @WAYS@
- **A build in which each store asks** (`CIGCOMPILE_BODIES=every-asks`) tries the questions of sections 2 to 5 on every script. In what ships most of them have none.
- **Thirty-five mistakes were planted,** one at a time, in what a body asks, knows and holds. Five scripts of the corpus see 27 by what is left at the end: each ring there hangs on one store, in a place where a compiler could think that it needn't tell of it (`walk/rings-that-one-store-closes.cig`). Four are seen by the generator's own tests, and one by the fenced heap, where a value lies in two places while the runtime looks (`walk/what-hangs-on-a-tree-that-holds-itself.cig`).
- **Three change nothing that anybody can see.** Not to ask whether a function captured the receiver: a ring that comes of it goes through that function, and the search of cig-script's 0027 finds it. To let something fresh go into a shared variable and call it fresh still: whoever reads the variable either knows what it has or calls nothing fresh any more. To say of a literal with an empty list in it that it's closed: that costs a question later.
- **On a heap that fences what was let go of, with a look at each store that asks:** the corpus and 1,030 random programs of fourteen families, each built in two ways. 2,404 runs, and none differs from the bytecode.
- **Counted:** 1,400 runs of programs whose data holds itself (`linked`) leave nothing at the end, and 1,460 of the older families have what the bytecode has.
