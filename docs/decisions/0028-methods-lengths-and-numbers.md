<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0028: Machine code calls a map's function, and has lengths and numbers itself

- Status: accepted and built, 2026-12-27
- Issues: otmof-ops/cig-script#388 (S5, experiments E6 and E7)
- Related: cig-script's decision 0030 (where the frame of a map's function lies), [0025](0025-machine-code-looks-for-itself.md), [0026](0026-one-plan-for-a-module.md), [0029](0029-the-plan-follows-functions.md)

## Context

Once one function's machine code calls another's ([0026](0026-one-plan-for-a-module.md)), a program waits for whatever machine code still asks the runtime to do. Counting those requests in 28 programs named the ones that matter: functions that lie in maps, `len` (5.6 million times in Havlak alone), and `float` with its relatives in `math`. The last ones cost twice: nobody knew the type of what they gave, so everything computed from it was a guess.

## The decision

### 1. `o.f(x)` is a call

Some names are no method of any text, list or map in the runtime. Under such a name, `o.f(x)` is a call of a function that the script put into the map, or it's an error. The body finds the field by the map's shape, as it does for `o.f`. It looks whether the value is a function of this program that takes as many arguments, and enters its body.

The registers of that function lie above all of the caller's, with the function's value first. The arguments of such a call may lie anywhere, and the caller may still read what's behind them. The runtime puts the call in the same place, so either of the two can finish what the other began. The result moves down to the call's own register.

Which names those are is asked of the runtime itself.

**And how many arguments its methods take** (amended on 30 December 2026). `o.cls.contains(o, x)` is how a script calls a function of a class: it lies in a map, and has the object as its first argument. A text and a list have a method `contains`, with one argument. So a call with two is a function of the script's or an error, as under any other name. It had stayed with the runtime for its name alone. Havlak of Are We Fast Yet makes 665,170 such calls. For each the runtime stood a frame up, found that it has no such method, and had the interpreter make the call. With the body making it Havlak takes 0.84 of the instructions and 0.81 of the cycles it took. The other ports don't have such calls, and take what they took.

**Where a method takes just as many** (`o.get(k)`, `o.len()`) the program says whose it is, as far as anybody knows. The analysis that follows functions through the module ([0029](0029-the-plan-follows-functions.md)) goes into the maps that have a function under the name. If one may be there, and nothing but a map comes to the call, or never did in the runs that a profile is of, the body calls that function by itself. It asks for a map first. A text or a list that comes all the same goes aside, where the runtime calls its method, and counts as no guess that failed. A map without such a function has the runtime's method, if there is one.

### 2. A length is read

`len(x)` and `x.len()` read how many items a list has. A text has its number of characters in its block once each of them is known to be one byte. For every other value the runtime is asked, and it has the error where there is one.

**A map's too** (amended on 30 December 2026). `len(m)` of a map is a load where its keys have a shape: that's any map of up to 32 keys that was asked for one. A larger one keeps its entries in a table, and its block says nothing, so the runtime is asked. `m.len()` stays the runtime's, since a map may have a function of its own under that name. Each check of a record asks for the size, and CigarScript has such a check at the door of each typed function that is called through a value. With the frame that was stood up for each of these calls, CD of Are We Fast Yet had spent 54% of its cycles in the runtime there: it takes 0.61 of them now.

**And a map's own `len` is a function like any other** (amended on 30 December 2026). A map can have a function under the name of any method, and `o.len()` calls that one. It may change the map, a list that somebody holds, a shared variable. A body made from a picture of its frame (0030) forgot what it knew behind every other method, and not behind this one, since for a list and a text it's a load. A program whose maps have such a function could read a list that was gone, and crash. So
- every method may run a function of the script's (`may_run_others`), unless whoever asks knows that `x` is a list or a text;
- of a value that's known to be a map the runtime does the call, unless the body calls the map's own function by itself (section 1), and all that's known is forgotten;
- where nobody knows what `x` is, a map leaves the body, and the bytecode calls whatever it has;
- what the runtime does aside, so that the code goes on with what it knew, may run no function at all, and a body that has such a place isn't made.

### 3. Ten functions on numbers

`float`, `int`, `math.floor`, `math.ceil`, `math.round`, `math.sqrt`, `math.abs`, `math.min`, `math.max` and `math.clamp` are a few instructions each. The types know what they give: an int, a float, or what they were given.

A float becomes an int by cutting off what's behind the point, for which both machines have an instruction. It gives nonsense for a float that no int is near, so the range is looked at first. `floor`, `ceil` and `round` correct the cut number by one where it's needed. Where a function raises (a NaN made an int, `math.abs` of the least int, bounds in the wrong order) the runtime is called and has the error.

**A quotient that only goes to `math.floor` or `int` is rounded where it's made** (amended 2026-12-30). The program's quotient of two ints is an int if there's no rest, and a float if there is one. So `math.floor(a / b)` divided twice, or made two floats and rounded their quotient. If nobody else reads that, the division gives what the function makes of it, and the function finds an int and has nothing to do. A positive divisor of the program's that is a power of two is a shift.

It has to be the same number. The float of a quotient lies between the same two ints as the quotient itself, which is at least `1 / b` away from either, as long as that is more than half the distance from one float to the next. With an `a` of up to 52 bits it is. A larger one, and a divisor that isn't above zero, go on aside, where the two instructions do what they always did.

### 4. A return lets go of what it was called through

`f(x)` through a value has that value in the register below the function's own, and the result goes there. The value used to be left in the function's registers until a later call took them. If nobody else held it, the closure and what it captured lived on. It's let go of at the return now, as the VM does.

### 5. A builtin that looks at nothing needs no frame

(Since 30 December 2026.) `t.slice(0, 3)`, `m.has(k)`, `str(x)`: 109 of the runtime's 178 builtins and methods are given their arguments and nothing else, and the runtime says so by their type (cig-script's decision 0048, interface 18). For each of these calls the interpreter ran the one instruction. So a frame had to stand, with whatever the instruction reads written to it and counted. Now machine code calls the builtin, if it takes three values at the most. They go in registers of the machine's as the body has them, lent, and what it gives comes back in two.

- **All that is known stays known** where the builtin changes nothing: which list lies where, what a field holds, that a register is lent an item.
- **Eight change the list or the map that they're called on,** and may let go of something that lies in there: `m.set(k, v)` does, of what was under `k`. Whoever was lent anything from inside of a list or a map holds it first, the arguments of the call too. Behind it nobody knows anything of lists and maps.
- **A method is found by what it's called on,** which the runtime looks at. A map may have a function of its own under the name, and a number has no methods. Then nothing is done, and the body returns at the call: the bytecode does it. Where the program puts a function under that name in some map, the call goes the way it went.
- **An error waits with the runtime.** The body returns with the pc of the call, and the VM finds the place by that.
- **So a call has one way out.** At first it had three: for an error, for what is done another way, and for a result of a kind that nobody expected. The last two went on in the second version of the block, which had to be made for that. cig-orchestrator's script had 12.5 MB of machine code with it for 7.8, and a start reads all of it: 34.0 million cycles for 24.6. The kind of the result is asked for by whoever reads it.
- **What it gives.** cig-script's decision 0048 has what one call costs. Of ten everyday scripts, one that counts words takes 0.72 of the cycles, one that reads records with errors in them 0.73, one that fills a page 0.87 and one that reads and writes a table 0.91. One that sums up groups takes 0.93, and the others 0.97 to 1.01. Machine code of the ten is 4.0% larger and cig-orchestrator's 3.5%, since a function that calls builtins may go in place now where it's short ([0031](0031-larger-functions-are-written-in-place.md)). That script starts in 1.02 times the cycles.

### 6. What a map has under a text is looked for once

(Since 30 December 2026.) `if m.has(k) { m[k] += 1 } else { m[k] = 1 }` looked for the key three times, and each time a frame stood for it. Now the runtime says where the value lies (`at_key`, cig-script's decision 0048), and the picture remembers it: the map's block, the key's, and the address. `m[k]` reads there, `m[k] = v` writes there, `m.has(k)` asks whether there is one, and so do `m.get(k)` and `m.inc(k)`, where an int is counted up in place.

- **It's known until some map may have got a key or lost one.** A write by a key that isn't there makes it, so behind any write that asked nothing is known of maps but this one place, and what the code has made sure of (below).
- **A key is known by its block.** Two texts of the same letters are two keys to the picture, and the runtime finds the same place for both. So what is written under one key ends what is known to lie under any other, and in any field, and what is written to a field ends it for every key. Where they lie stays known.
- **A freed text's block may come back as another text.** That is no danger: a register that names the key holds the text, and a text that grows where it lies is another value from then on.
- **Nobody is lent what lies under a key.** Whoever writes a field has to hold what others were lent from one of that name first, and here nobody knows the name. So a register gets a holder of its own. Mostly it's a number.
- **A map may have a function of its own** under `has`, `get` or `inc`. The runtime looks for it, and the body leaves there. Where the program puts a function under such a name in some map, the call goes the way it went.
- **No such key is an error,** and the bytecode's to raise.

| a loop over the keys of a map, compiled | instructions | cycles |
|---|---:|---:|
| `m[k] += i`, a map of 3 keys | 0.40 | 0.34 |
| the same, 8, 100 and 10,000 keys | 0.40 to 0.41 | 0.27 to 0.44 |
| `if m.has(k) { m[k] += 1 } else { m[k] = 1 }`, 100 keys | 0.28 | 0.28 |
| `t += m[k]`, 3 to 10,000 keys | 0.68 to 0.72 | 0.50 to 0.76 |
| the same with a key that is put together in each turn | 0.91 | 0.90 |
| `m[k] = i` under a key that is there, 3 to 10,000 keys | 0.80 to 0.86 | 0.55 to 0.81 |
| an everyday script that reads records with errors in them | 0.77 | 0.75 |
| one that reads tokens | 0.87 | 0.88 |
| one that sums up groups | 0.89 | 0.94 |

Machine instructions and cycles in builds as they ship, against the build that has all of this decision but this section. The machine code of these loops is 1.06 to 1.14 as large, that of ten everyday scripts 1.01.

**What was asked of a key is still known where ways meet.** (Since 31 December 2026.) This is how scripts group things:

```
if not groups.has(order.customer) { groups[order.customer] = [] }
groups[order.customer].push(order)
```

The one way has the place from the question, the other from the writing, and behind them the key was looked for once more. Three things carry it over:

- **The place is a variable's where the ways bring two.** It's kept if every way knows the place of that key in that map, and somebody can still name both. That the key is there is sure if all of them say so.
- **An answer holds on the way where it's yes.** `m.has(k)` said that the key is there, so `m[k]` doesn't ask there.
- **`m[o.k] = v` leaves alone what is known of `o`, if `o` is another map.** A new key moves what lies in the map that gets it, and in no other. But `m` and `o` may be one map under two names, and then the write may even go to `o.k`. So where a field of `o` is read again behind the write, the code asks whether the two are one: a compare and a jump. If they are, it goes on in the block's second version, where nothing is known any more. It asks about two maps at the most. A body from a profile, which has no second version where the runs met one kind of thing (decision 0047), leaves there instead. A profile doesn't record whether two maps are one. But if it happens often, the place is marked as any other that was guessed wrong, and the next build doesn't ask there and forgets what it knew. Nor does it ask at a write that no run came by while somebody watched. With a second version for this alone the first compile of a script that reads a log took 1.22 of the instructions.

Of ten everyday programs one does this, `group`. It looks for 7,892 keys a pass where it looked for 12,892, and takes 0.87 of the instructions and 0.92 to 0.93 of the cycles. Its machine code is 1.03 times as large, for the second version behind the write. The other nine are the same programs, but for `tokens`, which asks once less whether a key is there.

The question whether two maps are one stands at one place in the ten, `bench/compute` and the ports: at `group`'s write. A pass comes there 1,446 times, and saves 5,000 searches by it. In each of the two largest scripts it stands at one place outside of any loop, and they are 0.3 and 3.7 KB larger, of 9.4 and 8.4 MB.

What holds it: `runs/keyed.rs` counts the searches of a body. `tests/corpus/walk/a-key-is-known-where-ways-meet.cig` has the map that is written under the name that says the key, one that grows from its block to a table, keys that go or come between the question and the use, and three maps of which any may be the written one. In every third program of `DIFF_KEYED_RANDOM` keys are fields, of a map that may be the one they are looked for in. Sixteen mistakes were planted, one after the other, and each is seen. One of them nobody saw at first, an answer from before the key went, and the script has that case since then.

## What it gives

User cycles of the twelve programs of [Are We Fast Yet](https://github.com/smarr/are-we-fast-yet), in CigScript, built by default, on one performance core of an Intel Core Ultra 7. The numbers have [0029](0029-the-plan-follows-functions.md) and cig-script's 0030 in them: a method's call pays where the plan knows whom it reaches.

| program | before, M cycles | now | ratio |
|---|---:|---:|---:|
| CD | 193 | 108 | 0.56 |
| Havlak | 9,073 | 5,196 | 0.57 |
| Json | 108 | 86 | 0.80 |
| Bounce | 67.6 | 54.9 | 0.81 |
| NBody | 7.8 | 7.0 | 0.90 |
| Storage | 156 | 145 | 0.93 |
| List | 73.2 | 69.0 | 0.94 |
| Queens | 36.0 | 35.2 | 0.98 |
| Towers | 35.2 | 34.8 | 0.99 |
| Permute | 65.7 | 65.2 | 0.99 |
| Sieve | 43.7 | 43.5 | 1.00 |
| Mandelbrot | 136 | 136 | 1.00 |
| geometric mean | | | **0.86** |

The seventeen systems programs, written in CigarScript, take **0.82** of the cycles they took (geometric mean): spectral-norm 0.15, nbody 0.65, fasta 0.73, regex-redux 0.78, mandelbrot 0.80. The slowest of them is binary-trees at 1.02. The 25 small programs that cig-script counts take 0.94: closures 0.54, dispatch 0.45.

The rows are in [`docs/research/data/plan-costs/results`](../research/data/plan-costs/results), the files that end in `2026-12-27-evening.tsv`.

## What was considered

- **Remembering at each site which function was called last.** The function's row is one load away from its value, and the comparison would cost as much as the call's own question.
- **The processor's own rounding (`roundsd`).** Not every x86-64 machine these programs run on has it, and the result is an int, so the float would be cut all the same.
- **Counting a text's characters in machine code** where nobody has yet. It's done once a text and noted in its block, so the runtime does it once.

## How it's held

- Every shape a map's function can be called in, with 0 to 3 arguments, from registers and constants, in a call in place too: the value and what it captured are seen to be held once more during the call and once less after it.
- Each function on numbers against the runtime's own, on 34 numbers that lie at the edges: the halves, the last floats before an int, both zeros, NaN, both infinities, the least and the greatest int.
- Random programs whose functions lie in maps, and are exchanged there while a loop calls them.
- 58 mistakes were planted one at a time, and the tests see each of them.

## What would undo it

A method of the runtime's own under a name that scripts give their functions. The names are asked of the runtime, so such a call goes back to it then: slower, and still right.
