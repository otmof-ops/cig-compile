<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0030: A body is made from a picture of its frame

- Status: accepted, 2026-12-27
- Issues: otmof-ops/cig-script#388 (S5, experiments E9 and E10)
- Related: [0008](0008-native-code-on-the-vms-frame.md) (native code on the VM's frame), [0018](0018-a-function-and-what-it-calls-as-one.md) (calls in place), [0025](0025-machine-code-reads-the-blocks.md) (who holds what), [0029](0029-the-plan-follows-functions.md) (what a place may hold)

## Context

A body was made one bytecode instruction at a time. Each read its registers from the VM's frame, asked what they are, did its work and wrote the result back. Between two of them nothing was remembered but numbers of proven types. In programs made of objects, 45 to 50% of the machine instructions were questions: whether the register's old value owned memory, what tag the new one has, whether somebody has the object open, what shape it has. A ball's step in Bounce looks at one object eighteen times and asked all of it each time: 718 instructions, where Node takes 55.

A trial that kept a few more facts from one instruction to the next made programs slower. The facts met at joins, and the values under them had nowhere to live.

## The decision

### 1. The bytecode is walked once, with a picture in hand

The picture says of each register which *value* it has: an int, a float or a bool in a machine register, a pointer whose kind is known, or a tag and 64 bits nobody looked at. It says what is known of each list and map that was asked: where its items lie, how many there are, which shape it has, where a field lies and what is in it. Code is made from the picture and changes it. What was asked once isn't asked again until something could have changed the answer.

### 2. The frame gets a value late

Writing a register changes the picture and nothing else. The value goes to the frame where somebody else looks there: where the body leaves, and before the runtime runs an instruction. Both are ways aside, so the hot way hardly writes.

**Every guarantee of [0008](0008-native-code-on-the-vms-frame.md) holds at those places.** The frame, the steps, the loop the code is in and the pc are what the bytecode would have there.

### 3. A value is counted late

What is read out of a list, a map or a variable is *lent*: whoever it was read from holds it. It gets a count of its own when its register gets its place in the frame, and before the last holder of anything lets go, since that may be the one who lent it.

Letting go has one order, wherever it happens. Everything lent that is read later is counted. Then the old value goes. Then what was lent is lent again. If its count says that nobody else has it any more, the body leaves, with every register in its place. While an instruction hasn't done its work, what it still reads belongs to that, and a way out goes back to it, not on behind it.

**Amended 2026-12-31: who loses the one that lent it has a holder where ways meet** (otmof-ops/cig-script#388). `last = s` counts nobody: `last` is lent what lies in the place of `s`. A loop that makes `s` longer has it at home wherever two ways meet. So a way that brings another `s` puts it there first, the old text goes, and `last` gets a holder of its own. The other way has no such holder, and what they had in common was that `last` owns nothing. So the first way let go of that holder as well, and the next turn read a text that was gone. Now what is made of the ways has `last` at home, and each of them puts it there (`lose_their_lender` in `walk/joins.rs`). And where a way would still let go of something that is read behind it, the function gets no body.

A function that returns leaves what it had in its registers, and whoever uses such a place next lets go of it. Calls in place have registers there too. So after anything that may have run a function, nobody takes those places for empty. (The older generator did, and a list could stay counted for good.)

A closure is held by the call that runs it, and goes when that returns, if it was the last to hold it. The runtime is told where it lies, and needs no frame for that ([0036](0036-machine-code-fills-what-the-runtime-makes.md)).

**Amended 2026-12-30: a loop begins with empty places** (otmof-ops/cig-script#388). Whoever walks through a loop knows at its end what a turn leaves in the frame. At its head nobody does. So the head took each place that a turn writes to for one that may own memory, and every turn asked. The first walk believes now that a turn leaves nothing in a place that has no value of its own, and the ways into the loop empty it. Where a turn leaves something there after all, the function is walked once more with that known, and the loop has it as before: what a turn makes waits for the next one, since the runtime has room for that at hand then. What the next turn reads may lie in such a place, or be lent from there. Then there's no body before the second walk. A way is looked at last, when all is done that makes it fit the loop: that may put a value into such a place, and what goes from another may leave its holder there. No head says that an empty place lends anything.

### 4. A way aside has a road of its own

The back end keeps values in registers over a join when all ways but one are marked cold. So a check that fails leaves by an exit of its own, and an instruction has one way aside that comes back. cig Flint learned three things for this: cold ways may split and meet among themselves, a register that has a copy of a variable keeps it over a join, and what belongs behind a loop is not written in its turns.

### 5. A block has a second version, for whatever comes

Where a value isn't what was expected, leaving the body is right, and slow if it's the usual case. A loop over records from a file reads fields whose kinds no program text says, and would leave on every turn. So such a way goes on *aside*: from the same instruction, in a second version of the rest of the block. That one believes only what is proven, and asks the runtime where an instruction has no short form for what came. It goes on into the second versions of the blocks behind it.

**A build from a profile has them where its runs say so** (amended 2026-12-31, [0047](0047-a-build-from-a-profile-holds-what-the-runs-met.md)). Where they met one kind of thing at an instruction, the body leaves with any other. The next build has the second versions if that was wrong.

**A map may give a value and no place for it.** One of more than 32 keys keeps them in a table that machine code doesn't look into, and one without the key has nothing to show. The runtime gives what a read finds there, and the code goes on where it was: the picture knows what the field holds, and that it may lie nowhere. Leaving instead took 2.4 times as long in a loop that reads such a map. A write needs the place. So a function that writes a field of that name leaves where the runtime can't tell it.

The two versions don't meet until a loop begins. A loop's first block has one version, and a way that comes back to it from aside shows there what it brings. So the first version never forgets what it knows because of a value that seldom comes. A loop that takes numbers for floats is the exception: it has a general version of its own, and whoever went aside stays there ([0042](0042-a-number-is-taken-for-a-float.md)).

### 6. What a value may be is read from the program

[0029](0029-the-plan-follows-functions.md) follows functions to the calls that may find them. The kinds of values go the same roads: a sum of two ints is an int, and what is read from a field is what somebody put in one of that name. **It's an expectation.** Each is asked once, where the value comes from, and the body leaves where it isn't so. A profile, and the types a CigarScript program declares, say more.

Expectations are of registers, and two registers can hold one value. A value is of one kind, whatever is expected of the second register that has it.

**A value that surely is something else ends its way.** Two expectations can contradict each other: one was asked, and it's a list, and the next instruction expects an int. The body leaves there, whatever comes. So nothing is made of what would follow, and where ways come together that one isn't among them. Going on as if it were the int leaves a picture that says both, and the block behind it finds a list that a loop lost, or a count that nobody knows of.

**What was reckoned with is a number** (amended 2026-12-30). Where a field had an int in one place of the program and a float in another, nobody knows which it has now. But once something is taken from it, or added to it that is a number, it was one of both: anything else is an error there, and the body has left. So the picture knows its tag for a number's (`Picture::numbers`). Whoever writes the result over it doesn't ask whether the old value owns memory, and only writes the tag. Ways that come together keep what all of them know. An audited build looks at each such tag. `i_body.vx -= dx * j_body.mass * mag` is three instructions of twelve less, six times in NBody takes 0.93 of the instructions it took and 0.94 of the cycles.

### 7. Steps are counted a block at a time

At its start a block takes all its steps, if there are so many. If not, the body leaves there, and the bytecode stops at the exact step. A way aside gives back what was taken for the instructions it didn't come to.

**Amended 2026-12-30: a straight way is one block** (otmof-ops/cig-script#388, idea I138). The blocks were the plan's. The plan also cuts behind each read of an item and where a call in place begins and ends, for passes of its own, and at every cut the code asked for steps again: thirteen times for one move in Towers. A block of the walk begins now only where something jumps to, where the runtime enters, and where the interpreter's instructions begin or end. Queens and Sieve take 0.93 of the instructions they took, Towers 0.94 and Permute 0.95. Over 65 programs it is 0.991, and machine code is 0.974 as large.

**Amended 2026-12-30: a block takes what is sure to run behind it, too** (otmof-ops/cig-script#388). By single steps 5% of machine code's instructions asked for steps, in Bounce 14%: behind each `if` a block begins. How many steps are *ahead* where a block begins is one number for each block now, and every way to it brings that many (`walk/ahead.rs`).

- **It's the steps of what each way from there runs,** up to a loop's beginning, a return or a call. Where the ways differ it's the fewest, and an `if` whose condition holds asks for its own. Where each way has something to do and nobody else leads there it's the most, and the others give back what they don't need, which takes no question.
- **A way with more gives back, and one with fewer asks.** So any choice is right, and it's about the price alone. The way out of a loop gives back what the next turn would have taken.
- **A loop's beginning has nothing ahead,** since the VM may come in there. So a loop asks once a turn. A call that takes steps of its own ends what is ahead: behind it somebody has to ask in any case.

Bounce takes 0.87 of the instructions it took and 0.88 of the cycles, Mandelbrot 0.95 of the instructions, Towers 0.96, List 0.97 of both; ten ports together 0.967 and 0.98. It's held by random functions of `if`s, loops and returns, each entered with every number of steps up to what it needs: the bytecode goes on from where the body leaves, and ends as if it had run alone (`runs/budgets.rs`).

### 8. An error is caught in the frame

(Since 2026-12-30.) What is raised in a `try` is the interpreter's to raise. The body leaves at that instruction with the frame as the bytecode would have it, the interpreter finds the catch and puts the error into its register, and there the frame is entered again. So a function with a `try` differs in this from any other:

- **What the catch reads is in the frame wherever an error can come from.** Such a register counts as read by every instruction that the `try` guards (`live.rs`): what the instruction itself writes doesn't end that, since it raises before it writes. All instructions count, a `mov` too. In front of each statement stands a `steps`, which raises where the budget ends, and a catch is entered for that as well. Only the register that the error comes to is read by nobody. A variable that the catch doesn't read costs nothing inside the `try`.
- **A catch begins with nothing known.** It's a way in from the VM, as the head of a loop is. Its registers may be of any kind, since the error may have come from anywhere (`types.rs`), and so may what is caught (`reach.rs`). In the rest of the function a type is known as it is in one without a `try`. What a register is *expected* to have behind the catch is what it had where the `try` began, or what that wrote. (Until 2026-12-30 it was whatever its place ever had. A text that a script had read in front of a loop was none any more behind the first `try` in it, nor in any function that it was given to.)
- **The way that runs doesn't pay for that.** From the catch the code goes on in the second versions (section 5) up to where a loop begins, and there it brings what the loop expects, as a way aside does. When the catch's way met the usual one right behind the `try`, that forgot whatever only one of them knew: a loop over a list asked in each turn what its registers hold and where the items lie, and took 2.2 times the cycles of the same loop without a `try`. It takes the same now: 32 instructions a turn and 4.1 cycles, with and without. Of thirteen kinds of loop, with calls, texts, fields, floats and loops inside the `try`, twelve take the same to 0.4%. In the thirteenth the catch reads two things that the `try` writes, and there each write is a store.
- **A `finally` goes on behind whoever came into it** (`finally.rs`), and an error goes into it from the `try` and from the catch. So what is read behind any of these ways is in the frame when it ends. The kinds of the registers aren't proven in a function that has one, since the interpreter goes on from its end. That's a `finally` with one block for all of them. Most are written out ([0008](0008-native-code-on-the-vms-frame.md), section 5): then only errors come into it, nobody goes on from its end, and the kinds are proven as in any function.
- **The two instructions that open and close a `try`** are nobody's where the function is quiet ([0008](0008-native-code-on-the-vms-frame.md), section 5): the picture goes on over them. In a function that the VM keeps records for they are the interpreter's.
- **A loop may raise in each turn,** and then its body is left and entered again in each. So a way out for an error that a `try` of the function takes says that it counts, as one behind a failed guess does, and the runtime gives the way in up if there is little done between two of them (cig-script's decision 0008, section 4). A `cough` that is caught here counts too. An error that no `try` of the function takes ends it, and doesn't.
- **What the runtime raised is raised.** Where the runtime runs an instruction for machine code and that raises, the body leaves with the error. For two days it left the instruction to the interpreter then, which ran it a second time. Most only make the same error twice. But `stdin()` has read all there is when it finds that it's no text: the second time it read nothing, and the script went on with an empty text and no error.

Before that such a function was made one instruction at a time (below), and one `try` anywhere at the top of a script was enough for its main loop. Put in front of 25 programs of CigScript's `bench/compute`, an empty one cost 1.16 times the cycles, and in `mandel` 4.5 times. It costs nothing that can be measured now.

### 9. A variable that a function inside shares

(Since 2026-12-30.) Such a variable lives in a cell. The register carries it, and so does each function that captured it. What lies in the register's own place in the frame is older than the cell, and nobody reads it. So for the walk that register is always alive and never known: its place isn't written, isn't looked at and isn't let go of, all through the function (`is_shared`). Everything else in such a function is made as in any other.

**Machine code reads and writes the variable in its cell.** The lowering reads one by a `mov` and writes it by a `mov`, and by nothing else. The runtime says where the value of a cell lies that a register carries (`captured`, interface 17), once for each cell: it stays there for as long as the register carries it, and a turn of a loop goes on with what the one before asked for. From there on it's a variable like one that the function itself captured. What it holds is known until something runs that may write it. The instructions that give a register a cell are the interpreter's, and behind them it is asked again.

Asked by the interpreter for each of them, a loop that adds to such a variable took 800 instructions a turn, as many as the bytecode. It takes 37, where a variable that nobody shares takes 29.

**A function that has captured the variable writes it there as well,** whatever it gets. For anything but a number that was the runtime's, because the runtime remembers a variable that gets its first list, map or function: such a one may lead back to itself (cig-script's decision 0027). So that one write is the runtime's still. A text leads nowhere, and where a list lay there already the runtime knows of the variable. What lay there is let go of, as in a field of a map. A loop that calls a function which keeps the last text it was given took 152 cycles a turn, and takes 12 with the function in its place. One that puts a list there and gives back the one before took 158, and takes 13.

**It makes its calls by itself,** where none of them ends a cell. A call ends the cells of the registers from its first argument on, which are the called function's then. The lowering gives shared variables the lowest registers, in front of everything that comes and goes: of 323 functions here that have some, none has a call that ends one. A function that had would leave its calls to the interpreter.

One shared variable in front of 25 programs of CigScript's `bench/compute` cost 1.16 times the cycles, and in `dispatch` 3.3 times. It costs nothing that can be measured now. That takes calls in place too, which such a function has where they end no cell: one in place ends none ([0018](0018-a-function-and-what-it-calls-as-one.md)).

### 10. The old way stays for what is too long

A function is made one instruction at a time if its two versions hold more values than a body's stack has room for (64 KB). In real programs a body uses 536 bytes in the middle and 10.8 KB at the most.

And if it gets too long. Every way out writes to the frame what is alive there, so the code of a long function with many variables grows with both. The walk stops at 250,000 steps of the intermediate form. The longest function in the programs we measure takes 92,000. One of 900 statements over 48 variables would take 635,000, and wouldn't fit the stack in the end.

## What it gives

Static builds as they ship, beside the compiler before this change: the median ratio of ten pairs of runs, moments apart. For a set that's the geometric mean over its programs, with its 95% interval.

| | programs | cycles | instructions |
|---|---:|---:|---:|
| Are We Fast Yet | 12 | 0.71 (0.70 to 0.71) | 0.69 (0.69 to 0.69) |
| systems programs | 17 | 0.87 (0.87 to 0.88) | 0.83 (0.83 to 0.83) |
| the small programs of `bench/` | 25 | 0.86 (0.86 to 0.87) | 0.87 (0.87 to 0.87) |
| programs that only make things | 20 | 0.93 (0.93 to 0.94) | 0.95 (0.95 to 0.95) |
| large maps, missing keys, fields of many kinds | 10 | 1.08 (1.08 to 1.09) | 0.95 (0.95 to 0.95) |
| loops over values nobody expects | 246 | 0.90 (0.90 to 0.91) | 0.81 (0.81 to 0.81) |

The twelve one by one: Towers 0.49, List 0.56, Bounce 0.58, NBody 0.62, Queens 0.63, Json 0.63, Permute 0.71, Havlak 0.82, Sieve 0.88, CD 0.89, Storage 0.92, Mandelbrot 0.95.

The new pins are in these figures. By themselves they give 1.00, 0.99, 0.95 and 0.97 over the first four sets: a map that was read from data is a record now.

**What got slower**

- **Reading a map of more than 32 keys, or a key that isn't there:** 1.1 to 1.7 in small loops that do nothing else. The runtime finds such a field, before and now, and now the body keeps its registers over that request, all of them. The body leaves no more where it only reads: that took 2.4 times as long.
- **A closure that's made in place and called at once** (`bench/closures.cig`): 1.24. The runtime makes it and lets it go, and what the body knows is no help with either.
- **Values that aren't what's expected:** 20 of the 246 loops take more than 1.1, most of them with hardly more instructions. They go aside in every turn, and that's a jump to code that lies elsewhere and back. The worst, 1.37, joins two texts. The runtime does that, and a value that's lent goes to the frame for it and is taken back.

## What was considered

- **Remembering more in the old generator.** Tried first, and slower (1.07 to 1.25): facts were kept where ways meet, and nothing kept the values under them.
- **An optimizer behind the old generator,** which would take the repeated questions out. It would have to prove from loads and stores what the generator knows by construction: that an object nobody could have changed is unchanged. A store may be to any address as far as a back end knows.
- **Compiling to SSA with a graph and passes,** as V8's Turbofan and HotSpot's C2 do. The walk is the shape of V8's Maglev: one pass, no graph, most of the gain. What a graph adds (objects that never leave a function, loops that are turned inside out) can come later, on the same picture.

## How it's held

- **An audited build.** `every-audited` compares what the picture says with memory wherever it's used: a register's place has its value, or owns nothing; nobody left anything in the registers of a function that returns ([0037](0037-a-function-leaves-nothing-behind.md)); a known list still has its length and its items where they were; a field still holds what it held. A wrong claim stops the run where it's made. CI makes the builds from profiles this way too, the lying ones included. `loops-audited` does the same to what a build ships (`DIFF_BODIES=loops` with an audit). With a body for every function the runtime may come into each loop, and what it brings has a holder of its own. So only what ships has loops that know better, and a head there that called a place empty where a value lay had been seen by no audit. Looking takes room in the frame, up to eight times what the body itself takes. Where that is more than a frame may have, the function is made as it ships and isn't looked at: 18 of 485 bodies of random programs by Cranelift, one by cig Flint. As it ships the largest takes 17 of 64 KB.
- **Random programs of shared objects** (`DIFF_SHARED_RANDOM`): a few lists, maps and variables under many names, read, written, grown, replaced and dropped in any order. They found three faults that 7,450 comparisons over the corpora had not.
- **Random programs in which the last holder goes** (`DIFF_HELD_RANDOM`). In the ones above something else always holds an object too. Here every list and map is made for one call, and most statements move values about. The walk refused a function whose way out had a register that nobody had a value for. Behind that were three faults, one of which read a value that was gone, and no test had met any of them. On the version that had them, 38 of this family's first 600 programs differ.
- **Random programs whose objects are functions over what they share** (`DIFF_OBJECTS_RANDOM`), handed to small functions that call what lies in them. The CigarScript comparison had found that the first call of a method without arguments failed there, in 12 of 1,734 rows: the object was in the caller's register, and the runtime, which makes that call, looked for it where the small function has it. Every other family gives such a call an argument. On the version that had the fault, 3 of this family's first 60 programs differ.
- **Random programs that ask maps for names they may not have** (`DIFF_FIELDS_RANDOM`). `m?.a` gives null where a map has no such name, and `m.a` is an error there. The picture remembers what a field held, and a read without the question mark took the null that one with it had left. So a field also says that only `?.` has read it, until a read has proved the name. None of the ten families before this one asked for a name first and read it then.
- **A way out has every register.** A function where one has not is refused, and made the old way. So is one whose code breaks the rules of the intermediate form: that each value is there on every way to its use, and of the right kind. Every build looks at that, not only the tests' (2.3% of a build's instructions). In a build that audits itself both are errors. No function in the corpora is refused, and in the random programs only a few for their length.
- **Programs that no generator writes** (`DIFF_WRAPPED_RANDOM`): those of the other modes with parts of them in a `try` that something raises in now and then, and with variables that functions share. None of the others writes either. A hundred of these programs catch some thousand errors.
- **A runtime that spoils what it frees.** The suite's runtime (`--features count-values`) counts the lists and maps that a program leaves behind. It also writes over all memory it frees, holds it back for 4,096 more frees, and looks whether somebody wrote to it meanwhile. Machine code that reads a value whose last holder is gone would mostly find what was there, and print what it should. Here it finds a tag that no value has.
- **A heap with a fence.** Code that takes a hold of a freed value and lets go of it again leaves the pattern as it was, and no trace. So the runtime of the suite's `fenced` leg (`--features fence-heap`) has each block of up to 1 MB in pages of its own, and gives them back to the system when the block is freed. Whoever reads or writes there afterwards ends at that instruction. That found a list that a call had let go of and the code behind an error still held, which nothing else had seen ([0038](0038-what-a-call-is-given-is-lent.md)). Each block ends where its last page does, and the page behind that is nobody's, so a read behind its end is seen as well. That found code that took the first byte of a text before it knew that there was one. A block costs 6 µs so, and two of the mappings that the system has for a process. So no more than 24,000 are there at a time: 48,046 mappings, of the 65,530 that Linux gives. Any others lie on the other heap.
- **Random programs where a value outlives the place it came from** (`DIFF_OUTLIVES_RANDOM`). Texts, lists and maps go from one variable to another, into lists and maps and out of them, and what they came from gets something new on one way through the turn and not on the other. That is an ordinary loop: hand what the last turn kept to a list, make `s` longer, keep that, and begin anew when it gets long. On the version that had the fault, such a program of 16 lines printed all its 640 bytes right in a build as it ships and then never ended, three times out of three, since a text had been freed that something still read. Its bytecode takes 10 ms. No test we had showed it, on the heap with a fence neither, since none lets a value outlive its lender on one way only, unless by chance. Of 1,100 programs of the eleven families before it 2 have a place where that version goes wrong, and of the 201 scripts of the corpora none. 600 programs of the two families with such a place all ran right on that heap. Of this family's first 300 programs 23 have one, and 8 end there.
- **People who look for what is missing.** Two reviews went over this change before it was merged. One read who holds what, the other wrote scripts for what the random programs never write. They found a map of more than 32 keys that counted as false (such a map keeps its entries where machine code can't look), a check that could read a map that was gone, and the long functions above. The random programs have such maps now.
- **What got slower, program by program.** A mean over a set hides it. Each program that took more than 1.05 of its cycles was looked at by itself, and three losses came out that no test could show: a read from a map of more than 32 keys left the body (2.4 times), a body that left in every turn wasn't given up (1.2 to 1.5), and a closure made in place went inside the call that ran it (1.7).
- **Profiles that lie.** The suite builds each program from what a run saw, and from records changed to say something else: another kind at every instruction, at one register, or one kind too few, and another function at every call. That found two registers with one value of which the records said two kinds.
- **A script for each kind of road** that no other test took (`tests/corpus/walk`), found by a build whose code marks the roads it takes. The suite stops where a script of these folders is in none of its lists.
- **A profile is data from outside.** Any kind of record at any instruction makes a body (`tests/marks.rs`). A record of operands at an instruction that has none had been read all the same, for whatever numbers the instruction holds. Where one of them was no register, the compiler stopped.
- **Planted mistakes:** 95 in the code of the walk, one at a time. The scripts, the random programs and the builds from profiles see 88 of them. One more can only show with a runtime that adds a field to a map by itself (cig-script's decision 0032), and does there. Six are in lines behind which something else holds already: what the program-wide analysis says of a captured variable, the runtime's own way that comes in where a call in place ends, the first version's way that comes in behind a write, or that a loop keeps a field's value only where its kind is known.
- **The back end's random functions** have ways aside that split and meet, and several questions with one way aside: 2.8 million of them agree with the interpreter of the IR.

## What would undo it

A program whose values rarely are what they're expected to be leaves its body each time. The runtime counts such leaves against the steps the body did, and gives a body up that hardly does any (cig-script's decision 0008). So every way out that a loop may take in each turn has to say that a guess failed. That includes the one where the runtime answers that an instruction isn't for it. One that didn't say it kept a loop at 1.4 times the bytecode's cycles, and nothing a program prints would have shown it.
