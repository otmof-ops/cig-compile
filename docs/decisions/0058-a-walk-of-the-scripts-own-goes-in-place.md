<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0058: A walk of the script's own goes in place with what it's handed

**Status:** accepted and built, 2027-01-01 (otmof-ops/cig-script#388: idea I302)

- Related: [0018](0018-a-function-and-what-it-calls-as-one.md) (calls in place), [0040](0040-a-loop-over-a-list-begins-with-a-mov.md) (which loops walk the list itself), [0044](0044-a-builtin-walks-in-place.md) (`map` and `filter` in place); cig-script's decision 0019 (rows of calls in place)

## Context

`map` and `filter` go in place with the function that's written in the call. But a script that wants to walk something else writes its own:

```
pull each(xs, f) { for x in xs { f(x) } }
```

and calls it with `pack(x) { total += x }`. Havlak of Are We Fast Yet does little else: it has twelve such walks over its vectors and sets. A walk like that over eight numbers took 2,349 instructions and 350 cycles where the same loop, written out, takes 122 and 15. With five functions that take turns at one `each` it was 437 cycles, since a place holds what four functions need and no more.

Four things were paid for that nobody wanted:

- **The call through a value.** `f` may be anything as far as `each` knows. `each` itself didn't go in place, since it has a loop and calls somebody.
- **The function's value,** made for one call and dropped behind it: a block, what it captures, and all of the holders.
- **The copy of the list.** `for x in xs` sees each item as it was when the loop began. As long as nobody can say what `f` does, the loop takes a copy.
- **The variable's cell.** `total` belongs to two functions, so the bytecode has it in a block of its own. Each `total += x` reads it there and writes it back.

## The decision

**A call that hands a function to one that calls it goes in place, and in there the calls of that function do** (`splice.rs`). Whoever compiles the call knows both. So the question isn't which function `f` is, but only whether somebody else could want to know.

1. **Which function it is, is read from the bytecode.** The argument's register has it from a `closure` in front of the call, or from a variable that has the same one on every way to the call. An error is a way as well: it leads into a catch from the middle of its `try`, with whatever the variable had there. In the called function the argument is one that nobody writes over, and the call has it from a `mov`. That one may hand it on to another function that does the same, three deep. Then no question is asked, and no call lies behind it: there's nothing else that it could be.
2. **It goes in with its loop.** A function with a loop that calls others stays a call (0018). One that calls nobody but what it's handed is an exception: up to sixty instructions, and all such loops of a function together up to a hundred and fifty. The plan weighs the call by its heat as it does any other, so a walk that's called from twenty places goes in place at the ones that are hot.
3. **No value is made where nobody would read it.** That's so where the `closure` stands right in front of the call, and the called function does nothing with its argument but call it or hand it on. Then null lies in the register. What the function captured lies in the registers of the function around, and there it's read and written, as that one's own variables are.
4. **The loop walks the list itself where the function lets it.** That's the rule of 0040, asked once more with the function known: `each` with `pack(x) { total += x }` writes to no list. With `pack(x) { xs.push(x) }` it does, and has its copy.
5. **A variable that only such functions share has no cell.** If no value is made of any function that captures it, nobody else can reach it. So it lies in its register, like any other variable of the function around, and the loop has it in a register of the machine's. One function that is made and captures it as well, and it keeps its cell. The same holds for a function that is written in the call of a list's `map` or `filter` (0044): `xs.map(pack(x) { n += 1 .. })`.

### Who wants the function after all

The bytecode does. A body can stop in the middle of the walk, and whoever goes on there calls `f`, which is null in machine code's registers. And machine code calls other functions out of the one in place, and they can raise, or stop.

**So a row says where it would be.** Behind the rows of a body's calls in place there's one for each register that has such a function: the call whose frame has the register, and the instruction that would have put it there. That's the `closure`, or the `mov` that hands it on, or that has it called. Where the runtime makes the frames of these calls, it makes the function first, from the registers of the function around, as the `closure` would. It's then in every register where the bytecode has it.

- Where machine code goes on by itself after that, the registers have null again. It believes that, and would let go of nothing there.
- A frame that's there only to say where a call is (for an error's place, or while another function runs) needs no value of the function. It has its number from the call's row.
- Whoever leaves between the `closure` and the call goes on at the `closure`, and does what is between them again: other arguments are copied, and other functions made.
- What the function captured lies in the registers around wherever a body can stop in there, as long as anybody may read it again. That's no rule of its own: machine code in the place of the call reads it from there too.

**A variable without a cell has a row as well,** which names the instruction that gives it one in the bytecode. Before the body is entered the runtime takes the value out of the cell, and where the body stops it makes a cell for it again, in front of any frame and any function: whoever is made then shares it. An older cell can still be there, in a function that an earlier turn made. Nobody calls that one, and that's what the rule in point 3 says.

**The body begins where the function does.** The VM runs what a function begins with up to its first native instruction, and comes in there. For `roll total = 0` that was the instruction that makes the cell, and the null in it. Without a cell there's nothing left in front, so it comes in at once. (With the VM in front, it made the cell, and the way in took the value out again: that was a third of such a call.)

### When it is made

A walk that compares its function, gives it back, puts it into a list or a field, hands it to one that isn't in place, or captures it in another function: somebody could read the value there, so it's made in front of the call, as before. It's still in place if the called function is one of those that can be. The same holds for a function with a name, which more than one may call.

## What it gives

One walk over eight numbers, compiled, quick builds, one fast core: instructions and cycles, and in brackets what they are over the same loop written out.

| | its loop | before | in place | and no cell |
|---|---:|---:|---:|---:|
| `each`, one place that adds up | 122, 13 | 2349, 356 (19.2, 26.7) | 188, 62 (1.54, 4.64) | 156, 18 (1.28, 1.38) |
| `each`, five places in turn | 122, 15 | 2815, 430 (23.1, 29.3) | 186, 63 (1.53, 4.29) | 154, 17 (1.26, 1.15) |
| `fold`, five places in turn | 122, 15 | 2634, 430 (21.6, 28.9) | 132, 14 (1.08, 0.97) | 132, 15 (1.08, 1.03) |
| a list's `map` with a function that counts | 1963, 321 | 6274, 1201 (3.20, 3.74) | 6274, 1190 (3.20, 3.71) | 696, 97 (0.35, 0.30) |

What's left of `each` is some thirty instructions a walk. The items take what the loop's take. The last row was a call for each item since 0044 had left functions that write to a variable out of `map` and `filter`. Its loop makes the list by `push`.

A function that adds up with an `each` of its own, called 200,000 times over eight numbers, takes 428 million instructions and 70 million cycles where it took 1,030 and 185.

Havlak takes 0.72 of the instructions and 0.74 to 0.77 of the cycles. The other eleven ports of Are We Fast Yet, the ten everyday programs and the 25 of `bench/compute` have the same instructions to 0.4%.

## What it costs

**Machine code.** Havlak has 1.23 times as much, and CD 1.12 times. In CD the two walks are over what a frame of the simulation has, once for each frame, so nothing gets faster by it: a function that calls others for hundreds of instructions gains no more by being in place than a short one does, and nothing that we tried tells it from Havlak's before it runs. The other ten ports, the everyday programs and `bench/compute` have not a byte more, and the two large scripts of cig-orchestrator 624 of 12.9 million.

**The compiler** takes 1.22 times the instructions for Havlak and 1.13 times for CD. For Json and the two large scripts it takes 0.99, and for the ten everyday programs, which are small and have no such walk, 1.002 to 1.005.

## What stays

- **A variable that a function which is made shares as well.** It has its cell, and an `each` that adds up in it takes as long as a loop that does.
- **A method of the script's own,** `o.each(pack(x) { .. })`. Which function `o` has under that name nobody knows before it runs.
- **A walk with more than its function's calls in its loop.** `each` that also calls `log(x)` stays a call.
- **A function that has such a walk and shares a variable with it stays a call itself.** `pull added(xs) { roll t = 0; each(xs, pack(x) { t += x }); snuff t }` has a cell in the bytecode, so nobody puts it in the place of its calls, and machine code goes through the VM to call it: 1,816 instructions a call over eight numbers. With the loop written out it's in place, and takes 112. The rows would have to say of a function in place, too, which of its variables have no cell.

## How it is held

- The splicer's own tests run each function with its calls in place on the VM beside the program as it was, and say which registers have a row.
- Every place where the bytecode can go on is looked at when a body is made, and one where it would miss a function is an error (`splice/nobodys.rs`; below).
- Three scripts of the corpus: `walk/a-walk-of-ones-own` has the edges (errors out of the function, out of the walk and out of both, caught in each of the three; variables that are written; lists that the function writes to; functions that are kept, compared, replaced and handed on), `walk/a-function-nobody-made` machine code that calls a function out of the third call in place, and `walk/a-variable-that-gets-another-function` a variable whose function changes in every place where a script can write to it.
- A family of random programs, `DIFF_WALKERS_RANDOM`: thirty-two ways to walk a list with a function, handed one that is written there, one with a name, one in a variable, or none. Some are in the function that a list's own `map`, `filter` or another of its methods is given, and go over what that one is given. That variable gets other functions as well: on one side of an `if`, in a loop, behind a `break`, in a `try` in front of an error and behind it, in its catch and its `finally`, and in a function that captured it. The first form of the family didn't do that, and it was a reader who found that an error's way into a catch had been left out.

**What the table of steps showed.** `from_a_variable` in `walk/what-a-call-is-given` lost its machine code to this: `of(shared, put, i)` is given what a variable has, and `put`, in place inside of it, writes over that variable while `of` still reads its argument. The old value mostly had no other holder, so the body left in every turn, and after 64 of them its way in was closed. Now a register that was lent what a variable has gets a holder of its own in front of the write (`hold_what_it_has` in `walk/captured.rs`). Of 329 scripts seven have other code by it, six of them less.

**What the form before the three mends went through** (1 January 2027; the first joint round came after it). 1,000 programs of the family said what the bytecode says: as they ship, with every function audited at ten budgets of steps each, and after four warmed runs. In 7,074 runs of 167 programs machine code came at another place each time, 445 times with a second build behind the first. The suite held 36 of them with counted values, from true, lying and marked profiles. In the suite's late round machine code came to 16 more programs in 8,854 runs, with a second build in 1,438 of them, and the fenced heap held 16 others and the walks' scripts. Nothing differed, no list or map stayed that the bytecode would have let go of, and no audited build was refused. Without the way into a catch 9 of 400 programs say something else.

**Three faults that this form had** (1 January 2027). The first joint round found them, in 970 programs of the family that nobody had run before and in one script of the corpus under a profile that lies. Each is of one part alone.

1. **The bytecode had made the function already.** A plan for the function by itself leaves a `closure` over five variables to the bytecode, and has a way in right behind it, at the call. Machine code makes no such function and has no cell for the variable that it shares. So the VM came in with the function in its register, took the variable out of the cell, and the function read null from then on. Now the way in is in front of the `closure` (`Splicer::half_way`). The runtime sees to the same by itself: it closes a way in between such a `closure` and its call when it takes the body in, and enters none as long as anybody else has the cell (`Machine::takes_out_of_cells`).
2. **The interpreter made the wrong one of two.** `through(f, i, g)` with an `f` that nobody makes and a `g` that is made: all that lies between the first `closure` and the call belongs to that `closure`, since whoever leaves there begins at it again. The interpreter goes by that, too, and it's the one to make a function over more than four variables. It made `f`, and `g` stayed null. Now a function is made if another one is made in its way to the call (`Splicer::makes_what_is_in_the_way`). And the older generator, one instruction at a time, gets no function that nobody made and no variable without its cell.
3. **Nobody read the register of a function that everybody knew.** Of `g(xs) + g(xs)` the copies of `g` were left out as lent, which was right as long as a question in front of each call read where it's lent from. A function that is known for certain is asked for by nobody. So its register was as good as empty, and when the first call stopped in the middle, the bytecode copied null for the second one. Now such a function is copied.

A thousand programs of the family had run before, in four ways each, and none had shown the first two: one program in a thousand does. Since then the family has walks that give one of two functions back and walks that call theirs twice, functions that capture more than machine code can make one over, and a function that stops in the middle and is never in place. `walk/made-in-front-of-the-call`, `walk/another-is-made-beside-it` and `walk/called-twice-and-the-first-stops` hold the three. On the form before, 3 of the first 400 programs of the new family go wrong.

**A fourth fault, and this time the rows were right** (1 January 2027). The next joint round found it in a program of the family, from a profile that lies: the bytecode called null. Two of 2,520 programs did that which were lied to like this. Machine code had stopped right in front of a call in place, where the register that the walk's function belongs into still had the list that the call before it had given back. The runtime read the rows only where a body had stopped inside of a call. Now it reads them wherever one stops (cig-script's decision 0019, section 6). No lie is needed for it: of 360 small programs, drawn to find it, eight went wrong in an ordinary build with a body for every function. `walk/a-body-that-stops-at-the-call` has two such loops.

**And a function that was given up** (1 January 2027). In `each_of(m, pack(x) { t = asks(l, k) })` a function that nobody makes reads `k`. So `k` has a cell in the bytecode and none in machine code. Then `k` is the argument behind another such function, and the bytecode reads it into a register of the call's and copies that one to where the argument goes. Whoever leaves in front of the call does both copies again. The list of what these read named the register in between as well, which the first copy writes. If nobody had used that register before, the walk refused the function, and it was made the older way, which has none of these calls in place: nothing it gave was wrong, and its walks were as slow as before. Any variable with such a cell could do that, a number too, behind a function that is written in the call. Now what one of the copies writes isn't asked for. `walk/a-copy-of-a-copy` has such a variable handed on and never read, called, given back, compared, put away, and as the value that a sum begins with.

**Every place is looked at when a body is made** (`splice/nobodys.rs`). Runs had found all four, since nothing in the compiler looked for such a place. Now something does. It goes by the bytecode of the function and of each one in place, and by which `closure`s are left out, and by nothing that the splicer thought when it wrote the rows:

- Wherever the bytecode can go on, each frame that stands there has just the functions that it reads from there on. That's asked for every pc of every function in the body, catches included.
- No instruction that is still there reads a function that nobody made. Between its `closure` and the call stands nothing but copies.
- Nobody comes in where the bytecode has made such a function, or one that shares a variable which has no cell. And no function is made that shares one.

(The check began with a fault of its own, which the corpus and the first 13,000 random programs hadn't shown. In `rows.map(pack(row) => fold(row, pack(a, x) => a + x))` a builtin's walk has its registers behind all of the function's own, and behind those lie the ones of the functions in it. The check took each register that no call covers for one of the function's, found a function there that the bytecode doesn't have, and refused a body that was right. Now it says of each register first whose it is: a frame's, by whom the call in it is made, or a builtin's walk's, which the bytecode knows nothing of (`Spliced::whose`). `walk/a-walk-in-the-function-of-a-map` has such walks, and the random family writes them: 11 of its first 600 programs were refused.)

A body with a wrong place is not made. The older way of making one goes by the same rows, so the function gets none of its calls in place, and its line in the report says why. In the suite and in a build that audits itself it's an error.

Of 24 mistakes that had been planted in the splicer and the walk before, each tried again over 36 programs, the check refuses nine. Among them are rows that are left out (28 of the 36 programs are refused, and the other eight have no such function) and the first two of the faults above (29 programs and 4). It doesn't see the third, where a register that the bytecode reads was taken for empty. Nor does it see a captured variable that is looked for in the wrong register, or a function that is taken for another. The fourth it couldn't see: the rows were right, and the runtime is who reads them. So the runtime's own tests stop a body in front of each of its calls now, which they never did.

It costs a compile 1.006 and 1.009 times the instructions for the two scripts of the corpus that have the most such walks. For Havlak, CD and the large script of cig-orchestrator the two builds of the compiler differ by more than that, and in the other direction (0.98).

**Thirty-seven planted mistakes** in the splicer, the walk and the runtime. The generator's tests see 17 of them, the scripts seven, the runtime's own tests eleven more, and the family one: machine code that says less than there is of a function which nobody made differs in five of 400 programs. One is seen by nothing: a register that has a cell already when the body stops would keep that one, and none has. **Nine more** for the three mends: the generator's tests see five of them and the runtime's the other four. Two of the five nobody had seen at first, and have tests now. The older generator got walks that leave something out. And of two functions for one call the VM came in at the second, where the bytecode has made the first.
