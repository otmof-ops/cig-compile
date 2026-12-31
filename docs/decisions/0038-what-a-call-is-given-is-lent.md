<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0038: What a call is given is lent

**Status:** accepted and built, 2026-12-30 (otmof-ops/cig-script#388: experiment E20, its second step)

- Related: [0026](0026-one-plan-for-a-module.md) (one body enters another), [0030](0030-a-body-is-made-from-a-picture-of-its-frame.md) (who holds what), [0035](0035-a-variable-goes-home-late.md) (registers), [0037](0037-a-function-leaves-nothing-behind.md) (a function leaves nothing behind); cig-script's decision 0041 (the runtime's half, interface 16)

## Context

A caller wrote each argument with its tag into the frame of the function it called, and counted a holder for it. The function loaded it there again, asked its tag, and let go of it at its return. In List everything hangs on `x.next`, which was stored for the called function and loaded there again: 14% fewer instructions had taken 3% off its cycles. A study of the least that such a call can cost put the way through the frame at some 40% of a call's cycles.

The caller has the values in registers of the machine's, mostly knows their kinds, and goes on holding them while the function runs.

## The decision

### 1. The convention

A body takes `(context, how, R(0), a, b, c, d)` and gives back two words.

- **`how`** is one word. Its lower half is a resume point, or a mark that the function is called, with the tags of the first four arguments, a byte each. Its upper half says where the call was made. The called body stores the whole word into the call's record.
- **`a` to `d`** are the payloads of the first four arguments. Any others lie in the function's registers, as before.
- **What comes back** is a stop, or that the function returned, with the result's tag in the same word. The second word is the result's payload. One comparison says that a function has returned and gave what was expected.

### 2. Lent

The first four arguments lie in no register's place and are lent for as long as the call takes. A function counts a holder only where it keeps a value: where it stores it, gives it back, or writes it to its frame for somebody who looks.

The call holds what nobody else would hold for that long:

- a value that a field, an item or a variable's cell lends. The function may write there.
- a value that lies in the call's own window. That place is the called function's now.

It lets go of it behind the call. A value that the caller's own register keeps, a constant, and what the caller itself was lent need none of this.

**The register that keeps it has to have it now.** The picture says who lends a value where a register gets it, and that may be long ago. Meanwhile a loop has written something else over the lender, or a run came in from the bytecode, which has every value at home and lets go of what nobody reads. Then the value lies in the register's own place, or only in a field that the function called may write to. For the body's own code that is no harm: where the last holder of anything goes, everything that is read and lent is held for the time, and whatever has no holder left is kept or makes the body leave. A call has no such net. So it takes a value for lent only if the lender's register has this very value in its place, or was itself lent it for good.

**What a loop's head says has to be so on every way into it.** The head is made of the ways that are taken most. The bytecode's way in isn't one of those, nor is a way that comes aside, nor what comes back from further down in the loop. A character of one byte is a text that the runtime has for good. One of two bytes is a new text, and only its variable's place has it, so the code goes on aside with that. So a head doesn't say of a value that it's lent for good, but that it is or that the register's own place has it. A way on which somebody else lends the value stores it there first.

### 3. The caller's frame

Nobody looks at a caller's registers while the function that it called runs well. So before a call only that goes to its place which the called function could take from somebody. Where the function comes back in another way, cold code behind the call makes the frame whole, and only if there is no way on.

**What was only lent may be gone by then.** The register that gets the call's result counts as read behind the call, and nobody holds what it had before. `len(o.n)` leaves a field's list in the register that `o.size()` gives its result to. That function may put another list into the field and raise. The cold code took the old list for the register's value, and wrote one that was freed into the frame, with a holder more. So it forgets what that register had. It also looks whether everything it writes was held before the call, or is lent by something the called function can't reach. A function where that isn't so gets no body.

**What a call in place was lent is read there, too.** Behind a raise the runtime makes a frame of each call in place around the one that raised, with what that was given. `size_of(p)` in a loop is such a call, of an item `p`, and calls `o.size()`. Where all goes well nobody reads `p` behind that. So nobody held it, and a `size` that takes its own object out of the list and raises left a freed one to be read (`tests/corpus/walk/what-a-call-in-place-was-lent.cig`). It's held before the call now, as whatever is read again.

**What is older goes first.** A register that is written over keeps its old value in its place until the place is used, since that costs least. It doesn't wait for as long as a call takes. The function may make something as large, and a loop that makes a list by a call would hold two of them: Json took 2 MB more so from its third turn on. So before a call every place lets go of what is older than its register's own value, and so does the place that gets the result. A register that is still read is written to its place for that, with a holder of its own first: what lies there may be its own value, and nobody else have it. Only a place in which the picture knows of something is asked. (With each one asked that *may* own something, Permute took 1.08 of the instructions.) In a call by index this is one better than the bytecode, which keeps the last result until the new one is there.

**The same where the body leaves.** The bytecode goes on there and has written over those old values. It may make the next call itself, and then one of them would stay for as long as that takes. So a way out lets go of what waits in the place of a register that nobody reads. And before it puts an argument where a call in place has it, it lets go of what lies there. (Two ways out of one instruction may share an exit, where all that is read is the same on both. The exit looks into such a place if either of them may have left something there. Until 31 December 2026 it went by the first one alone, and a list that only the second had left stayed until the program ended.) The ways out that let go of the same registers share one end, and that is 1.4% more machine code over 51 programs. A question at each way out would be 4.4%.

### 4. One way in

The runtime calls a body as bodies call one another, on the record that it has made for the call already. So a function's beginning is made once, for arguments that are lent.

It was made twice at first: once more for the runtime, which has the arguments in the frame, each with a holder. That second beginning went on into a second version of the whole function. With the two other reasons for second versions, arguments and results of other kinds than expected, the code of nine programs grew from 3.10 to 5.10 MB. Without them it is 3.25 MB.

### 5. What nobody expects

Where all calls that there are give an argument of one kind, the body asks for that kind in the same comparison that asks whether it is called. It refuses anything else before it has done anything, and the VM runs the call. The runtime counts that as a failed guess, so a function that is always called so is given up at its beginning like any other. A result of another kind than expected leaves the caller on a guess.

### 6. The older generator

It keeps its frame whole. It writes what it is lent into its registers, counted, and hands over from there.

### 7. What a function gives is let go of where it was asked for

A function used to let go of the closure it ran as. Its caller does now, and of a result that nobody keeps as well. In a loop that makes something, calls it and drops it, that happens in every turn, and the usual call for it saves every register first. So the picture says of a register that the runtime has just made what is in it. Where that goes, the code makes an ordinary call.

### 8. A number that comes into a loop in two kinds

`half = n / 2` is an int where `n` is even and a float where it isn't. Where `n` is known to be an int, and arguments mostly are now, the code expects an int, and the float comes along a way aside. A loop behind that has one version, which took ints alone, so the whole loop ran as bytecode for an odd `n`. Such a value is of either kind in the loop now, and is asked there.

### 9. A call in a `try`

A catch reads the frame. What it reads is alive at every instruction that its `try` guards ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)), and the last of those is the end of the `try` itself. So all of it is read behind each call in there, and where the function called goes wrong, the cold code behind the call writes it to the frame as it does for any way out. A call that goes well stores nothing for the catch. A loop of calls with a `try` around it takes 0.82 of the instructions it took, and one with the `try` in each turn as many as before: what costs there is the `try` itself, whose two instructions are the interpreter's.

One register is not among them: the one that gets the call's result, for a catch that reads what it had before. The lowering writes no such call. If there is one, the runtime makes it, with the frame whole.

A `finally` that isn't written out goes on to whoever came into it, so what any of them reads counts as read at each instruction of the `try`. Such a register may lie in the window of a call in there. The window is the called function's, and nobody reads it behind the call.

**A function that has a `try` itself is called like any other** (amended on 30 December 2026), if the VM keeps no record of its tries (cig-script's decision 0038, section 5). It was the runtime's to call before, and a loop that calls one mostly got no machine code at all. Its arguments are lent to it like anybody's. What its catch reads goes to its frame on the way out, lent or not. It comes back with the stop of the error, and the caller has the runtime carry the call on. That finds the catch by where the error was raised, and the bytecode runs the function from there to its return.

A loop that calls such a function in each turn, in builds as they ship, against the interpreter making the call. User mode on one core, the least of five runs:

| what the function does | instructions | cycles |
|---|---:|---:|
| nothing is raised, and it writes a variable of the top level | 0.08 | 0.09 |
| nothing is raised, and it returns out of the `try` | 0.11 | 0.22 |
| an error in one call of fifty | 0.10 | 0.11 |
| an error in every second call, and a loop of 50 turns behind the catch | 0.79 | 0.90 |
| an error in every second call, and the catch raises another one | 0.89 | 0.91 |
| an error in every call, out of a function that it calls | 1.06 | 1.05 |
| an error in every call, its own | 1.16 | 1.15 |

Where every call raises, this is a loss. The function's machine code is given up after 64 errors, as anybody's is that a loop raises in. The loop around it stays machine code and has the runtime make each call then, which takes 200 to 400 instructions more than a call that the interpreter makes for itself. 47 programs that call no such function take what they took, to 0.13%.

## What it gives

Both as they ship, against the commit before it, on one performance core, 30 rounds (CD and Sieve 20), the heap laid anew in each:

| port | cycles, 95% interval | instructions | machine code |
|---|---:|---:|---:|
| List | 0.796 [0.788, 0.801] | 0.88 | 1.36 |
| Permute | 0.867 [0.844, 0.883] | 0.88 | 1.22 |
| CD | 0.889 [0.873, 0.903] | 0.93 | 1.16 |
| Queens | 0.927 [0.916, 0.934] | 0.94 | 1.26 |
| Towers | 0.944 [0.934, 0.956] | 0.95 | 1.21 |
| Storage | 0.962 [0.953, 0.973] | 0.96 | 1.20 |
| Json | 0.972 [0.961, 0.983] | 0.97 | 1.14 |
| Sieve | 0.982 [0.967, 0.997] | 0.99 | 1.09 |
| Bounce | 1.007 [1.000, 1.013] | 1.00 | 1.11 |

In the mean of these nine that is 0.925 of the cycles. Havlak takes 0.99 of the instructions, and its cycles vary more from run to run than the two builds differ. Over 65 programs the instructions are 0.990 in the geometric mean, and in nine runs each none takes more than 1.003.

**What costs more.** Machine code is 1.15 times as large over 51 programs. A call that the VM makes of a body costs the VM more: it takes the arguments out of their registers and gives the result back. Only a function without machine code of its own has its calls made so. Of 300 random programs, whose functions run a few times each, five take 1.03 to 1.05 of the instructions, and all of them together 1.003.

## What was considered

- **A register that is itself the holder,** as a state of the picture. It touches every rule there is: joins, ways aside, returns, the audit. Nearly all of the gain comes without it, since the call's own code can hold a value for the time of the call.
- **An argument's tag asked at its first use.** That needs a second version of the function for the other kinds, in every function that is called.
- **The runtime's own way into a function's beginning,** as above.

## How it's held

- **An audited build** asks of everything that a register is lent whether it still has a holder, wherever it looks at the frame.
- **A heap with a fence** ([0030](0030-a-body-is-made-from-a-picture-of-its-frame.md)). The freed list above was in nobody's test. The corpus had such a call, under the name `len`, which the runtime makes. Under another name a program crashed as it ships, and printed what it should with an audited build, on the heap that spoils what it frees, and in most folders: where the heap lies depends on the length of the folder's name. With the fence it ends in every run.
- `tests/corpus/walk/what-a-call-is-given.cig`: arguments that go from where the caller had them while the function still reads them; read again behind the call; kept, given back and dropped; more than four; written over in the function; of kinds that no call shows; with an error on the way; called back by a builtin.
- `tests/corpus/walk/what-an-argument-is-put-over.cig`: two calls in place, one behind the other, and an error in the second. On one of the two ways there the first one's list still lies where the second one's argument goes. The suite's count of what is left behind sees it.
- `tests/corpus/walk/what-a-called-function-raises.cig`: calls that fail, with a catch around them that reads numbers which lie nowhere but in the machine's registers, and values that the function called has written over meanwhile. In place, through a value, as an object's function, one in another, and with a `finally` on every way out.
- `tests/corpus/walk/what-the-last-turn-gave.cig`: a call's result that takes the place of the last one, where somebody still has that, where the call reads it or a part of it, and where the call goes wrong.
- `tests/corpus/walk/who-has-it-by-now.cig`: a value whose lender has something else when a call is made, behind a loop and inside of one, copied, given and kept, with a function that takes it out of the field that has it too; an error's way back into a loop, whose variables have something older at home; and a character of two bytes, and its copy, in loops that mostly have one of a single byte.
- `tests/corpus/walk/what-a-raise-takes-along.cig`: a function puts something else into the place that a value came from, and raises. The caller had that value in the register of the call's result, in one that is read again, or in one that a function in place was lent.
- **The suite counts how many values a program has at a time** (`tests/differential/alive.rs`), in the legs whose runtime counts them: 8 more than its bytecode at the most. That says something where the bytecode has little else, so `one-large-list-*.cig` have one large list at a time, one script for each way in which it could stay too long: where the result goes, in a variable written over before the call, and in one that hands it on from turn to turn.
- **A family of random programs with large lists** (`DIFF_LARGE_RANDOM`), a hundred rows each: variables get them from calls, hand them on, are written over and get the next one. The other families' values are too small to be seen in a count.
- **A family about who holds what for whom** (`DIFF_LENDERS_RANDOM`): copies, fields with the same value, functions that take it out of there, errors that are caught, and characters of one byte and of two. A loop leaves some of the variables as they were, since its head says who lends a value only of those. Of 100 such programs 12 crash with a compiler from before these rules.
- **The generator's tests** call bodies as the runtime does: with lent lists that stay the caller's, with a closure that lies in no register, and with kinds that the body refuses. Two of them count who still holds the last call's result while the next function runs, one who holds a value whose lender has another by now, and one who holds a character that came to a loop aside.
- **Every guess about arguments and results made wrong on purpose:** a compiler that expects what never comes, over the scripts and random programs of nine families. The output has to be the same.
- **Random programs** of thirteen families, seven thousand in three modes each, audited, on a runtime that counts what is left behind, and 160 of each kind on one with debug assertions.
- **24 planted mistakes.** Four turned out to be none: the code is more careful there than it has to be. Of the others two were seen by nothing. A value that a field lends matters two calls down, where a third function writes over the field, since the function called holds what it was lent while it lets go of anything. And what the result's register had before is read behind the call only where an object's function is called under a name that isn't a method of the runtime's too. Both are in the corpus now.
- **A heap with fences:** a runtime that takes each freed block's pages away, under random programs of 17 families, each put into a loop. A program that runs once through seldom comes back to a loop's head. That found the wrong belief about lenders, which seven thousand programs had not shown: what was read had been freed, and still had the right value in it.
- **Steps in machine code:** none of 50 programs has fewer by a hundredth, and none of 300 random ones by two thousandths.

## What would undo it

A function that mostly keeps what it is given. It counts each argument then, as its caller would have.
