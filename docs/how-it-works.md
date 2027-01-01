# How it works

cigcompile is a Rust command line that reads a CigScript script, checks
it the way `cig check` does, and writes it as a program that runs with
nothing installed. This page is the map, for contributors; the design
decision is in [the backend record](decisions/0001-backend.md).

## What a program is

A program is the cig runtime with a payload appended, in CigScript's
payload format 2 (CigScript's
[docs/PROGRAMS.md](https://github.com/otmof-ops/cig-script/blob/main/docs/PROGRAMS.md)
has every byte; cig-compile's record 0004 has the reasons):

```
+-------------+--------+---------+----------+----------+-------+---------+
| cig runtime | record | padding | source   | bytecode | table | trailer |
+-------------+--------+---------+----------+----------+-------+---------+
  cig's binary  JSON     zeros     the        stage b    64 B a  56 B,
  for the       (name,   to 16     script     only: the  section "CIGPROG2",
  target        stage,             (DEFLATE   module     (id,    lengths,
                opt, ...)          from 4 KiB)           sha256) head sha256
```

- The **record** says what the program is: its name, the script's file
  name and sha256, the cig it runs on, the compiler, the **stage**, the
  level it was built at (`opt`, from `-O`), the target triple, the
  runtime's sha256, and `own_flags` when every argument is the
  program's (`--args direct`, or the script's `pack { own_flags: true }`).
- Each **section** body starts at a file offset that is a multiple of
  16; the **table** names each one with its sha256; the **trailer**'s
  head sha256 covers the record and the table. A start reads the
  trailer, the record and the table, a constant amount, and a body only
  when it uses it.
- **Stage `b`** programs carry the `bytecode` section: the module
  `cigscript::lower` lowers the checked script to, at the program's level,
  verified, loaded in this cig's VM at build time, and written as
  `serialize_module` writes it (its own `CIGB` header and BLAKE3
  included). cig's VM runs it through the same run as `cig run`. The
  script stays in `source`, for `--interp`, an error's quoted line and
  `--chains`.
- **Stage `c`** programs are stage `b` programs with a `native` section
  after `bytecode`, made by `crates/cig-codegen` for the program's
  target: with cig Flint, cig's own back end
  ([decision 0011](decisions/0011-our-own-back-end.md)), or with the one
  `--backend` names: it and Cranelift each make code for x86-64 and for
  aarch64. It holds two kinds of machine code:
  - **Entries.** `cigscript::lower::lowered_with_cir` gives the IR the
    bytecode was lowered from and `cigscript::lower::cir::infer` the
    types of every function for each row of argument types it is called
    with; a function whose every value is an int, a float, a bool or
    null is compiled whole for each such row
    ([decision 0005](decisions/0005-what-goes-native-first.md)).
  - **Bodies.** The bytecode itself is compiled, function by function,
    to code that runs on the frame the VM made: each register where the
    bytecode has it, and one the compiler proves to be an int, a float
    or a bool kept in a machine register meanwhile. Whatever has no
    machine code the interpreter runs on the same frame, so every
    construct is in every body. A plan decides, loop by loop, what is
    worth machine code, and a function none of whose loops pays gets
    no body ([decision 0008](decisions/0008-native-code-on-the-vms-frame.md);
    the generator's [README](../crates/cig-codegen/README.md) has the
    plan and its figures).

  The section's layout is cig-script's `cig-native` crate's; it lies at
  a file offset that is a multiple of 65,536, and cig maps its code from
  the program's own file, read and execute and never writable, and
  enters it from the VM ([decisions 0006 and 0007](decisions/0006-native-code-in-a-program.md)).
  Beside it lies a section `pieces` with the hash of each 16 KiB of that
  code, which cig's own `append2` makes: so on Linux a function's code is
  read, checked and mapped when the function is first called (cig-script's
  decision 0051).
  The same input gives the same bytes, which is what lets
  `cigcompile verify` hold a program's native code to its script.
- **Stage `a`** programs carry `source` alone, and the tree-walker runs
  it.

A build with no `--stage` makes the best of the three that can be had
(`stage_of` in `src/build.rs` is the one place that choice is made):
stage `c` where the target loads native code, its runtime runs stage
`c` programs and something of the script compiles; else stage `b`
where the script lowers; else stage `a`, with a note. Which stages a
runtime runs and which bytecode it reads is read from its own bytes,
once a build (`Runs::of`); one that reads another bytecode than this
compiler writes gets a stage `a` program, with a note, and `--stage b`
and `--stage c` are refused there with `E1012`. `--stage c` where the
target loads no native code or
the runtime runs none is refused with `E1011`, before anything is
written and, for the target, before a runtime is fetched; `--stage b`
or `--stage c` on a script that does not lower is refused with `E1010`.

At start, cig looks at itself: when it finds a trailer at its end, it
is a compiled program, so it reads the record and runs its stage's body.
When it doesn't, it's just cig. A program's record starts where its
runtime's image ends, so a program cut short or written after is
damaged (`E1050`), never cig.

`src/build.rs` makes the bytes (`program_bytes`: the library's
`program::Build` and `append2`); `src/verify.rs` reads them back part by
part. The same inputs give the same bytes at either stage.

Why a runtime and a payload is in
[the first decision](decisions/0001-backend.md), and what makes the
machine code after it in [cig Flint](decisions/0011-our-own-back-end.md), cig's own back end.

## The runtime search

`--runtime`, or `CIGCOMPILE_RUNTIME`, names the cig a build is
appended to. With neither, the search for this machine is:

1. `cig-runtime` beside this compiler (the one `cargo build` writes
   alongside `cigcompile`).
2. `cig` on `PATH`, when its `--version` is the one this compiler was
   built with.
3. cig's own release for this machine, fetched once and held to the
   sha256 this compiler pins.

For another machine (`--target` names one that isn't this one), the
search is always cig's release asset for it, fetched once.

A static Linux target asks for a static runtime: cig's Linux releases
are static musl builds, and a runtime found here that is dynamically
linked would tie its programs to this machine's glibc. Such a runtime
is passed over for step 3. With step 3 out of reach (offline,
`CIGCOMPILE_OFFLINE=1`) the build is refused with `E1008`.

A dynamic runtime named with `--runtime` is used, and the build warns,
naming what the program needs:

```
warning: /usr/bin/cig is dynamically linked, so its programs need glibc 2.39 to start
  and will not run on most Linux machines; cig's release for x86_64-unknown-linux-musl
  needs nothing (build without --runtime, or cigcompile fetch first)
```

## Pinned digests

`src/digests.rs` carries the sha256 of every runtime cigcompile will
accept from a release: cig's assets, as its release published them,
for the cig version `Cargo.toml` pins. The file is generated by
`ci/digests.sh v<tag>`, which calls
`gh release download -R otmof-ops/cig-script -p 'cig-*.sha256'` and
writes the Rust table.

The file also says which stages of program that release's runtimes
run (`STAGES`, `"abc"` for cig 1.26.0). `ci/digests.sh` downloads the
Linux x86-64 asset, holds it to its published checksum, and reads the
mark a cig carries in its own bytes (`cig-runtime-stages=`; a cig that
carries none runs `a` and `b`). `cigcompile targets` reads `STAGES`
for every machine whose runtime would be the release, and a refused
`--stage c` names `cigcompile fetch` as a way to a runtime only when
`STAGES` holds `c`.

A test holds the file's version to `cigscript::VERSION`, the one
cigcompile is compiled against, so a release that forgets to run
`ci/digests.sh` fails `cargo test`. Another holds `STAGES` to the
asset itself wherever the asset is on the machine: the copy
`cigcompile fetch` keeps, or the file `CIGCOMPILE_RELEASE_ASSET` names.

A checksum fetched beside the asset would prove nothing against a
tampered release; one built into the compiler does. `--runtime` names
a runtime by hand (a cig built from source); cigcompile checks that
it is cig of the pinned version and that its format matches the
target (an ELF for Linux, a Mach-O for macOS, a PE for Windows). It
does not check that it is cig's release build.

## The build index

`<cig home>/cache/compile/index.json` remembers what each program
was built from: its script's size, mtime and inode; the runtime's
file id; the pass settings and the back end; the sha256 of what was
written. A build
that would write the same bytes reads neither the runtime nor the
program, runs no check, and touches nothing — not even the file's
mtime. A no-op rebuild of hello takes about a millisecond.

The index is a shortcut. Lost or damaged, the next build does the
work and writes it again. It is not needed to run a program, and it
is not needed to verify one.

## Writing an output

Every write is a temp file beside the final path, renamed over it.
A build that stops halfway, or whose signer fails, leaves the old
program there, or none — never half of a new one.

A build that writes more than one thing (`--sign`, `--sbom`,
`--emit oci`, `--emit deb`) writes to a staging folder beside the
`--out` first and moves them into place only when every step has
succeeded. See [shipping](shipping.md#all-or-nothing-staging).

## The IR and the passes

The IR, its passes, and the lowering to bytecode now live in cig-script, as
`cigscript::lower`; their reference is cig-script's `docs/LOWERING.md`.

## The box is Linux's

cig's box is the copy-on-write layer and namespaces it uses on Linux
to keep a burn from touching the file system until the whole burn is
ready. Elsewhere it is not available: a boxed hop falls back to the
tin, or is refused.

A compiled program is cig for its target, so a program for a
non-Linux target has no box either. `cigcompile targets` says so in
the "missing" column: `no box (E777, E763)`.

## The differential suite

`tests/differential/` is cigcompile's correctness floor: every
CigScript script in the pinned CigScript checkout is run under `cig
run`, then as a compiled program, and the plan, the output, the exit
code and the files left behind must agree. It fails on any
difference. It holds the code `cig-cherry` makes for `cig cherry warm`
to the same runs (**Warmed**, below).

```sh
CIGSCRIPT_SRC=../cig-script cargo test --release --test differential
```

It covers CigScript's examples and error corpus, its `tests/scripts`,
and the `cig` fences in its docs. It also holds every `cig explain`
page a program shows to `cig explain`'s, in every output mode, and
runs CigScript's portability probe through cig and with every script
built into a program (`ci/cig-compiled.sh`).

Beyond the pinned scripts, the suite reads a generator: `DIFF_RANDOM=
<seed>:<count>` makes that many programs (functions, declarations,
loops, `try`/`ashtray`/`finally`, pipelines, and burns under `out/`
that cough and roll back), runs each one, and shrinks a differ to the
fewest statements that still differ. The kinds below have a switch of
their own each, and `DIFF_EVERY_RANDOM` is for all of them, which is what
the nights ask for. Every pull request runs 100 from
a fixed seed; nightly runs a thousand on macOS and Windows, in four jobs
of 250 and eight of 125, and 540 on each of two Linux machines, where a
program is built some twenty ways, in six jobs of 90. A job no
runner took is run again, at most twice, by a workflow that starts when
the night's has ended.

A **typed corpus** (`tests/corpus/typed/`, 38 programs) corners
arithmetic. Each program keeps its arithmetic inside functions that
take and return only ints, floats, bools and null, the functions stage
`c` compiles to native code ([decision 0005](decisions/0005-what-goes-native-first.md)),
and prints from the top level: recursion and mutual recursion, a
function of eight parameters, `while` and `for` loops over every shape
of range, `break` and `continue`, integer overflow at both ends of
`i64` (`E503`), modulo by zero (`E502`) and by -1, the negation of the
smallest int, float division by `0.0`, a NaN reaching an ordering, a
NaN as a condition, an int beside the float it rounds to, the truth of
each type, the call depth at the limit and one past it (`E506`), a
range wider than the limit (`E512`), and the step budget spent inside
a function, inside a nested call and outside any loop. Two programs
are for what a body compiles: a range written as a value (the case the
checked build found the type pass wrong on), and a list's elements
read and written by an int: numbers of each kind, a write over what
was there, one list under two names, elements that are strings, lists
and maps, a list that grows inside the loop that reads it, a map and a
string in the list's place, and indexes past the end and below zero. Every error is
there caught, with its kind, message and line printed, and uncaught.
The suite compares each at every stage it runs.

A **typed random mode** (`DIFF_TYPED_RANDOM=<seed>:<count>`) makes
more: functions over ints, floats and bools, calls between them
bounded by a counter, constants drawn from the edges of `i64` and
`f64` as often as from the middle, and a top level that calls each
function with several rows of argument types inside a `try`. A program
that differs is shrunk as `DIFF_RANDOM`'s is.

A **nested random mode** (`DIFF_NESTED_RANDOM=<seed>:<count>`) makes
programs that do nothing but read and write inside lists and records that
lie in one another, `grid[y][x]` and `m.rows[i].l[k]`, in short loops.
Among every few statements is one after which something is not where it
was, or has another name: a row replaced, grown, shrunk or given a field,
a list put in the place of another, one row in two places, a row in a
variable, a call that does any of it. Machine code keeps what it learned
of a row from one statement to the next, and this is what would show it
kept something too long.

A **called random mode** (`DIFF_CALLED_RANDOM=<seed>:<count>`) makes
programs whose loops call small functions on numbers, which call one
another: with the loop's number, with what it adds up, with an element of
a list, with what another call gave. Machine code does what such a
function does in the call's place
([decision 0017](decisions/0017-a-small-function-is-written-where-it-is-called.md)),
and gives the whole call back to the runtime wherever it cannot go on. So
the numbers come from the edges of `i64` and `f64` often enough that calls
fail in the middle, and a variable or an element changes its type now and
then. `tests/corpus/calls/` has a script by hand for each edge such a call
has, which every run of the suite compares.

A **placed random mode** (`DIFF_PLACED_RANDOM=<seed>:<count>`) makes
programs whose loops call small functions on lists, maps and texts. Machine
code has those in the call's place too
([decision 0018](decisions/0018-a-function-and-what-it-calls-as-one.md)), but
such a function cannot be begun again once it has written a field or pushed
an element: where machine code stops in the middle, the bytecode goes on
there, in a frame that is made for it. So the functions fail in the middle, at
an index past the end, a field that is not there, a value of another type;
they return early, call one another and themselves; the loops hand them lists
that change under them; and errors are caught inside the loop, outside of it,
or by nobody. `tests/corpus/placed/` has the scripts by hand.

A **through random mode** (`DIFF_THROUGH_RANDOM=<seed>:<count>`) makes
programs whose loops call functions through values. With a profile, machine
code of the functions a run saw there is where the call was, each behind a
question whether the value is that one
([decision 0019](decisions/0019-a-call-through-a-value-is-written-for-the-functions-it-had.md)).
So the functions come in families that take the same: named ones, lambdas, and
closures that read and write what they captured, two of them on one variable
now and then, or on one that the calling function has too. A family has up to
six, and a record holds four. The loops make new ones as well, by a function
that is in place itself, and call them at once, later, or in another loop.
`tests/corpus/through/` has the scripts by hand.

A **shared random mode** (`DIFF_SHARED_RANDOM=<seed>:<count>`) makes programs in
which one list, map or variable goes by several names. Machine code remembers
what it learned of a value: how many items a list has and where they lie, where
a map has a field and what is in it, who holds what
([decision 0030](decisions/0030-a-body-is-made-from-a-picture-of-its-frame.md)).
All of that is known by one name, and ends when the value changes under another.
So the programs give a few objects many names, and read, write, grow, shrink,
replace and drop them in any order. `tests/corpus/walk/` has the scripts by hand.

An **objects random mode** (`DIFF_OBJECTS_RANDOM=<seed>:<count>`) makes programs
whose objects are functions over variables they share: a channel, a counter, a
stack. Small functions are given such an object and call what lies in it, without
arguments, with one or with two. They are written where they are called, and what
they were given stays in a register of the caller. The runtime makes the first
call of each function, so it has to find the object where the small function has
it. The other modes call such functions with an argument, which a register of the
small function's own holds then.

A **fields random mode** (`DIFF_FIELDS_RANDOM=<seed>:<count>`) makes programs that
ask maps for names they may not have. Machine code takes a field from where an
earlier read found it. That read may have been `m?.a`, which gives null where a map
has no such name, and then `m.a` is still an error. So the maps come from literals
over five names, with some of them in any order. They pass through variables, lists,
fields and calls. Half of the programs have functions that give a map another name or
take one from it, and the reads are somewhere else.

A **keyed random mode** (`DIFF_KEYED_RANDOM=<seed>:<count>`) makes programs that look
into maps by texts. Machine code asks once where the value under a key lies, and reads and
writes it there until some map may have got a key or lost one. So the loops here ask, read
and write the same few maps by keys and by the fields' names. Two variables may have one
map, and two texts the same letters. In between keys come and go, in functions that the
loop calls too, and some maps grow into tables.

A **sought random mode** (`DIFF_SOUGHT_RANDOM=<seed>:<count>`) makes programs that look
for something in texts. Machine code looks for one character by itself, eight bytes at a
time, and a `replace` that finds nothing gives the text it was given. So the texts here
have every length about a few words, with characters of several bytes in them and the few
that could be taken for a text's length. What comes back is written over the old text,
kept beside it, made longer and looked into again.

A **builtins random mode** (`DIFF_BUILTINS_RANDOM=<seed>:<count>`) makes programs
that call builtins as values: `len` in a variable, in a list or a map, given to a
function, captured, and as what a list is mapped with. A function of the script's
takes over what it is given. A builtin reads that where it lies and leaves it there.
Machine code doesn't know which of the two it calls, and goes on behind both alike.

A **held random mode** (`DIFF_HELD_RANDOM=<seed>:<count>`) makes programs in
which the last holder of something goes. A register that got its value from a
field, an item or another register is lent it, and machine code counts it only
when whoever holds it is about to let go. In the shared mode that moment seldom
comes, since the script's own variables hold every object too. Here each list
and map is made for one call, and nothing but the function's variables and each
other hold them. Most statements only move values about: out of the middle of
something, into something else, or away. The generator knows the kind of every
variable, so that nearly all of them do something.

A **large random mode** (`DIFF_LARGE_RANDOM=<seed>:<count>`) makes programs whose
variables get lists of a hundred rows from calls, one after the other. They hand them
on, are written over, and get the next ones. A list that stays a little too long changes
nothing that a program prints. A build that counts values (`--features count-values`)
says how many there are at a time, and that is held to the bytecode's number.

A **lenders random mode** (`DIFF_LENDERS_RANDOM=<seed>:<count>`) makes programs whose
variables are copies of each other, of arguments, and of what a field or an item has.
Functions take a value out of a field while a variable has it still, errors are caught in
between, and a loop leaves some of the variables as they were in front of it. Only `len`
and `==` look at a value before the end, since machine code does these by itself.

A **moved random mode** (`DIFF_MOVED_RANDOM=<seed>:<count>`) makes programs in which
values change places. Records that hang on each other are taken from one chain and put in
front of another, items of a list are swapped, turned round, moved up by one or sink in a
heap, and between the two halves of a move something raises now and then, or is of another
kind than before. Machine code takes the holder along with such a value (decision 0054).

A **told random mode** (`DIFF_TOLD_RANDOM=<seed>:<count>`) makes programs that ask one
thing after the other: conditions of several parts, small functions that say yes or no, and
which character a text is, by several in a row. An answer is kept in a variable now and
then and asked again, and a part of a condition may raise or change what the next one asks
about. Machine code goes on where an answer leads (decision 0055).

A **grids random mode** (`DIFF_GRIDS_RANDOM=<seed>:<count>`) makes programs over tables
of numbers. Lists of lists have several names, two indexes are one now and then, and rows
change places, get longer, or are put for others in the loop that reads them. The numbers
are of both kinds, as their quotients are, and some of those are rounded.

A **trees random mode** (`DIFF_TREES_RANDOM=<seed>:<count>`) makes programs of functions
that call themselves twice or more and soon end for some arguments. Such a function has
its short way in front of each call of itself (decision 0018), and whatever it does before
its first question it has to do once, on either way.

A **turning random mode** (`DIFF_TURNING_RANDOM=<seed>:<count>`) makes programs of
functions with a loop that call nobody, which go in place of their calls (decision 0018).
A turn writes to what the function was given, goes on early, returns or raises, and the
call is in a loop itself, in a `try` or in neither.

A **mixed random mode** (`DIFF_MIXED_RANDOM=<seed>:<count>`) makes programs whose
values are of any kind, one after another at the same place: ints, floats,
texts, bools, null, lists and maps, from lists of all of them and from
`json.parse`. Machine code is made for the kinds it may expect, and has a second
version for whatever else comes, which hardly runs in programs that keep a
variable to one kind. Some of the functions reckon with numbers of both kinds, at
their edges too. The others compare, ask what counts as true, ask for the kind,
and move values about.

A **wrapped random mode** (`DIFF_WRAPPED_RANDOM=<seed>:<count>`) takes the programs of
the other modes and changes them. Runs of statements go into a `try`, most of them with
something that raises now and then, in one of eleven ways, and the catch shows variables as
it finds them. Some have a `finally`, with a catch or without. It writes a variable now and
then, raises, leaves by a `break`, a `continue` or a `snuff` of its own, or has a `try` or a
loop in it. And variables are shared: functions that read and write them stand behind
their declarations, are called here and there, and some of them are kept until the program
is nearly over. No other mode writes either, and everyday scripts have both all the time.

An **outlives random mode** (`DIFF_OUTLIVES_RANDOM=<seed>:<count>`) makes programs where a
value outlives the place it came from. After `last = s` machine code counts nobody: `last`
is lent what lies in the place of `s`. Then `s` gets something new, on one way through a
turn and not on the other, and `last` alone has the old one. So these programs have texts,
lists and maps that go from one variable to another, into lists and maps and out of them,
and whatever they came from is written again on one way out of two. A freed value often
still reads right, so the heap with a fence is where this mode finds the most.

A **gaining random mode** (`DIFF_GAINING_RANDOM=<seed>:<count>`) makes programs whose maps gain
keys. They make objects field by field, from `{}`, from a literal, or from what a function or
`json.parse` gave them, with a second name for the same map, functions that give it a key or take
one from it, and somebody who asks for its keys in between. Machine code puts a new field behind
the last one by itself, and from there on the map has another shape under each of its names.

A **rings random mode** (`DIFF_RINGS_RANDOM=<seed>:<count>`) makes programs whose objects have
functions that hold them. The functions are called on an object that nobody else has, kept when
it's gone, replaced, taken out, and captured by other functions, and some let go of the variable
that they were called through and go on. The runtime lets go of an object as soon as nobody but
its own functions holds it, so somebody has to hold it as long as one of them runs.

A **linked random mode** (`DIFF_LINKED_RANDOM=<seed>:<count>`) makes programs whose lists and maps
lead back to themselves: trees whose nodes name their parent, lists that are walked both ways,
graphs, tables whose rows name the table. They're made in a loop, kept by a part of them, taken
apart and closed again, and tied to one another, and what they have is read through the links.
Some go into themselves and are never read again, by a store and by what a function of the library
does, some are made from their leaves upward, and in some a list is taken out of the object that is
being put together while something is made that goes into it. A ring that nobody told the runtime of
stays, which only a build that counts its values can see (decision 0059).

A **walkers random mode** (`DIFF_WALKERS_RANDOM=<seed>:<count>`) makes programs whose functions
walk a list with a function that they're handed: thirty-two ways to write `each`, `fold` or
`first`, called with a function that is written there, one with a name, one that lies in a
variable, or now and then none. That variable gets another function wherever a script can write to
it, in front of an error and behind one. Machine code has such a walk in the place of its call, with the
function in it, and doesn't make that one where nobody would read it. So some of the walks give
their function away, compare it, keep it or put another in its place, and errors come out of each
of the calls.

A **looped random mode** (`DIFF_LOOPED_RANDOM=<seed>:<count>`) puts a loop of 25 turns around
the programs of the other modes, but for their functions and what those name. A program that
runs once hardly comes back to where its machine code began. In a loop every way in and out
meets what the turn before has left. With `--features fence-heap` the suite's runtime ends a
program at the first touch of anything that was freed, so a turn that reads what another one
let go of differs, and not only where the memory holds something else by then. Each block
there ends where its last page does, and the page behind it is nobody's. So the program ends
at a read behind a block's end as well.
`CIG_LOOKS=always` in the environment has the runtime of such a build, and of one with
`--features count-values`, look for what nobody can ask for any more at every function that a
program makes, at every store that may have closed a ring, and at all that it remembers for that.
What this lets go of too early is read soon. In a build that counts, every other program of objects
that hold themselves (`DIFF_RINGS_RANDOM`) and of data that does (`DIFF_LINKED_RANDOM`) runs that
way whatever the environment says. Nothing waits for a look then, so what machine code has more at a
time is something that it keeps. The others run at the runtime's own pace, and may have as much more
as may wait (cig-script's decisions 0027 and 0050). The suite says how many went each way.
`DIFF_KEEP=<folder>` writes each random program there, to be read or run by
hand.

Two more folders of scripts are of what loops ask the runtime for most, which
machine code asks once or not at all
([decision 0020](decisions/0020-a-push-without-copies-and-fields-of-several-shapes.md)):
`tests/corpus/pushes/` adds texts, numbers, lists and maps to lists that have
other names, are walked, or are no lists; and `tests/corpus/shapes/` reads and
writes fields of maps that differ in their keys, or change them on the way.

**Bodies everywhere** (`DIFF_BODIES=every-checked,every,loops`). A build
gives a body only to a loop that pays, so most of a script stays
bytecode and most of the generator would never run. For the tests the
compiler makes two other builds of each script's stage `c` program
(`CIGCOMPILE_BODIES`): one with a body for every function and machine
code for every instruction that has any, and one that also compares
each type the compiler proved with the register's real value at every
instruction that relies on it. Each is one more program held to the
same `cig run`, in every mode and through the step-budget sweep, so
every inline form, every way into a body and every claim of the type
pass meets every script in the corpus. Every pull request runs both.
A third build, `loops`, has what the program that ships has, and is
audited as the others are: where the runtime may come into any loop, a
loop's head never knows enough to be wrong about it.

Two more are for the heap that fences what is freed
(`DIFF_BODIES=held-late,held-early`). A register is mostly lent what it
has, and holds it by itself where that may go. Some of that the
compiler sees coming, and has the register hold it early, which costs
less than to find out when it goes. Whether it sees right must not
matter to what a program reads. So one of the two builds never sees it
coming, and the other always does.

And one is for data that holds itself (`DIFF_BODIES=asks`). Most stores
ask nothing of it, since the program's text says that no ring comes of
them. In this build each one asks, so the questions meet every script
and not only the few whose data leads to its own kind.

**From a profile** (`DIFF_PROFILE=seen,lies,each,plan,marks,some,part`). With a profile of a
script's module, `cig-cherry` compiles an arithmetic, comparison or
index instruction that saw one type an operand for that type alone,
behind a test ([decision 0010](decisions/0010-guesses-in-the-generator.md)).
And it **holds a register on a guess**: a value every reader saw as
one type, an int, a float or a bool, is kept in a machine register as
a proven one is, where a recorded read is sure to follow each place
it is compared (a value a test sends past the site that recorded it
is not held). Its tag is compared once where it is written, and
where the body is entered; a value of another type there makes the
body leave, with the frame whole, and the interpreter goes on at that
instruction. A body that holds a guess can be entered at the first
instruction of each of its loops, so after a leave the body is entered
again there, and runs the first turn that starts with every register
it holds there of its type. In every body, guess or none, only what is
read again is stored at a way out and compared at a way in, and what
the frame has already is not stored again: a guess held for one read
costs a compare and a load, and a loop's limit is written to the frame
once. The plan weighs such a body as it runs (an instruction on held
registers as the proven form, each guarded result with its guard), so
a profile can change which loops get machine code. No register is held
on a guess in a function with a `try` or a burn.
The suite makes two more stage `c` programs of each script that way,
with `each` up to three more, and with `plan` up to three more again:
the lies of `each`, one held guess at a time, compiled with the bodies
the plan itself makes (`cig-cherry bodies --rule loops`). A body made
for every function is entered whatever its guesses do; the plan's is
under the runtime's give-up rule, so these are the builds in which a
guess that fails at every turn closes its resume point and the
bytecode has the loop back. Those builds have two floors in
`tests/differential.toml`: the scripts with a build that runs a site of
the lied-about guess as machine code (`planned`), and the scripts with
a build whose own run says it closed a point (`closing`).
For `seen` it records the profile itself: `cig __feedback --profile`
for every run of the case in every mode, with the case's files and
arguments, the records joined. So the guesses are of what the runs
then meet, and the code behind each test runs. For `lies` it changes
one side of every operand site of that profile to a type that side
never saw, and keeps what the other side saw: the left at an even pc
and the right at an odd one, so that some guesses fail at their first
test and some pass it and fail at the second (a float beside the int
that was added; a list read by an int where a string was). Those
tests fail whenever they run, and the interpreter runs the
instruction, or the body leaves on the register it held. For `each`
it asks the generator which registers the bodies hold on a guess from
the recorded profile, and makes a build for each of a sample of them
(all of up to three; of more, the first, the middle one and the last)
from the profile made to lie about that one register and nothing
else: an int where floats were seen, a float where ints were. That
body holds every other register truthfully and leaves on the one,
which is where a leave has registers to write back. A build from a
profile is held to have the same bodies and resume points as the
build from none (with a body for every function a loop's first
instruction is a resume point already). Each program has a body for every
function and is held to the same `cig run`, in every mode and through
the step-budget sweep.

The module `cig-cherry` is handed is the one `cig run` keeps for the
script, lowered under the name `""`, because that is the module
`__feedback` records and a profile names its module by its hash. A
compiled program's own module is lowered under its file's name: the
same functions and the same code, another hash. So the suite lowers
the script as `cig run` does and puts that module and `cig-cherry`'s
answer into the stage `b` program it built. `cig-cherry` refuses a
profile of another module, so a lowering in the suite that is not
cig's own fails the script's row with both hashes.

A profile that gives no site a guess leaves the code as it is with
none, and such a build passes whatever the build with a body for
every function passes. So three counts are held to floors in
`tests/differential.toml`: `guessed`, the scripts whose recorded
profile changed the code `cig-cherry` made, `lied`, those whose
lying profile did, and `held`, those with a build from a lie about
one held guess in which the generator holds that register as the lie
says, and whose code is not the recorded profile's (a lie that only
made it drop the guess is not counted). The suite's
last lines print them, with how many held guesses the scripts had and
how many got a build.

`DIFF_PROFILE=some` is the build `cig-cherry --auto` makes when part
of a script does not pay: the plan's own build from the recorded
profile, typed entries and bodies, with a seeded half of what the rule
of volume would weigh left out. The suite's profiles hold no volume
(`cig __feedback` writes them with a quantum of 0), so the rule's
answers are given and not weighed, through a way into the generator
that only the suite reaches (`cig_codegen::script_section_leaving`).
Everything else is the rule's own: a typed entry that compiled code
calls stays with its caller, and a function whose entry went is
planned again and may get a body. So a function with machine code
calls one with none, and one with none calls one that has it. The
seed is the first eight bytes of the sha256 of the script's name, and
the choice is drawn again in each round of the generator's judging,
so a run repeats; the log says the seed and what was left out
(`left out   <script> (DIFF_PROFILE=some, seed 0x…): fn2 in round 0;
in the build: [1, 3]`). A build that left something out must differ
from the plan's, and one that left nothing out must be it byte for
byte. A build with everything left out is the stage b program again
and is not made; the scripts with a build in which something was left
out and something kept have a floor (`some`).

`DIFF_PROFILE=part` is the build from the recorded profile without a
third of its sites, as if no run had come to those instructions. A
script's own runs come to all that the next one does, in the suite. With
other data the next run goes where none has been, and there the build
goes by the text or by nothing, next to code that goes by what the runs
met. The sites are chosen by the script's name, so a run repeats.
The program that runs is then made once more by an analysis that lies
(`cig_codegen::misled`): two of three kinds of value it names are others, and
most field instructions are told a literal that made some other map. All it says
is a guess, and a program made from wrong ones has to do the same.
Before it builds any script so, the suite builds one of its own from
64 seeds: the same seed twice gives the same bytes, and among them is
a build with a function compiled where one it calls is not, and one
the other way round.

**Warmed** (`DIFF_WARMED`). `cig cherry warm` compiles a script's
typed entries (a function compiled whole for a row of argument types)
and its planned loops once, with [`cig-cherry`](commands.md#cig-cherry),
and keeps them in cig's tin, where every later `cig run` of the script
loads them. Where native code loads (Linux and macOS on x86-64 and
aarch64, Windows on x86-64) the suite runs every script that way as
well: `cig cherry warm` in a home
laid out for the case, with this build's `cig-cherry` first on its
`PATH`, then every run of the case as `cig run` on its default engine
in that home, put back as `warm` left it before each run. A warmed run
is held to the tree-walker as a stage `c` program is, in every mode
and through the step-budget sweep; it is `cig run`, so the warnings of
its check are compared too.

A warmed run that loaded nothing runs its bytecode and says what the
tree-walker says, so those rows cannot tell whether native code ran.
Each warmed run therefore names a file to cig
(`CIG_INTERNAL_NATIVE_STATS`), where a run that found native code for
its script leaves one line when it ends:

```text
attached=1 loaded=yes entered=0 steps=0 refused=0 entries=1 unit=yes
```

| field | what it says |
|---|---|
| `attached` | the bodies (planned loops' code) in what `warm` kept |
| `loaded` | `yes` when the run took the native code `warm` kept, `no` when it took none of it |
| `entered` | the functions whose body the run loaded |
| `steps` | the steps the bodies counted |
| `refused` | the functions whose body was asked for and not used |
| `entries` | the typed entries in what `warm` kept, one for each row of argument types |
| `unit` | the typed entries' code, which is one unit: `yes`, a call found a typed entry for the types of its arguments and the unit was loaded for it; `no`, no call got that far; `refused`, one did and the unit did not load |

A run builds nothing before it needs it: a body the first time its
function is on top, the unit at the first call a typed entry takes. A
function that has a typed entry and a loop is called through the
entry, which runs the whole function natively, its loop included, and
counts no step in a body; the line above is such a run.

One more row a script reads the lines
(`warmed_runs_really_ran_native_code`). For a script `warm` warmed,
every run left exactly one line, with `refused=0`, a `unit` that is
not `refused`, and `loaded=yes` wherever `attached` is above 0. A line
with `attached=0`, `loaded=no` and `unit=no` passes: the script has
typed entries and no planned loop, and the run made no call one could
take, as a run stopped by a step budget of one or two has not. No run
of a script with nothing to warm left a line. A second row a warmed
script (`no_warmed_script_fell_back_to_its_loops_alone`) reads what
`cig cherry warm --verbose` wrote on standard error: `warm` keeps a
script's loops alone, without its typed entries, when the compiler has
none to give or lowered the script to another module than the one cig
keeps for it, and says so there in one line. The suite fails on any
script `warm` says that of: every other row of the script passes on
its bytecode and its loops.

Three counts are held to floors in `tests/differential.toml`:
`loaded`, the scripts whose first run took native code; `ran`, those
whose first run counted steps in a body; and `typed`, those with a
run that says `unit=yes`. The floors are counted over the scripts the
suite carries, so they are the same with and without the generated
programs, and the suite's last lines print the counts beside them.
`ran` and `typed` are two halves of one account: a loop in a function
that is called through a typed entry counts under `typed` and not
under `ran`. `DIFF_WARMED=0` leaves the way out and `only` runs it
alone. `off-native` gives the warmed runs `CIG_NATIVE=0`: every row
passes and all three floors must fail, which is how the floors are
seen to fail.

**Left to warm itself.** A script's own runs have it compiled
(otmof-ops/cig-script#339): wherever the warmed way runs and cig starts
a compiler by itself (the suite asks cig, with five runs of a script of
its own, and its log says where it starts none), each program
of the checkout's `bench/compute` is also run five times in one home
that starts empty, with nothing asked of it but `cig run`, each run
waiting for what it leaves behind (`CIG_AUTO_LOWER=wait`,
`CIG_WARM=wait`). Each of these scripts is under 4 KiB, so its first
run keeps its module and is on the VM. One that goes on for long asks this
build's `cig-cherry --auto` in that run what pays, and is in the answer before
it ends; for the others the second run asks, where a function was sampled four
times or more. The rest run on what was kept. (A longer script has two
runs on the tree-walker first, unless its first goes on and starts over on the
VM.) Each of the five is a row,
held to one run on the tree-walker as a warmed run is: output, exit
status, files, record and journal, and the engine its record names. A
sixth row holds what the runs said of native code: none before a
compiler kept some, the kept entry found by the fifth run with nothing
refused, none where nothing was kept, and no compiler that failed.
Those programs are in the suite for this alone (no program is built
of them): they are the scripts long enough to be compiled unasked.
Two counts have floors in `tests/differential.toml` (`[self_warmed]`):
the programs that had themselves compiled, and those whose fifth run
counted steps in native code or ran a typed entry. `DIFF_WARMED=self`
runs these rows alone; `off-native` gives their runs `CIG_NATIVE=0`
too, no run asks a compiler, and both floors must fail.

So are **programs nobody wrote** (`DIFF_ALONE=<seed>:<count>`): so many of
each generated kind whose calls make what they work on (typed, called, placed
and through random), and as many with one of each in one script, which is longer
than what cig lowers in a first run. A generated program is over in some hundred
steps, and nothing would ever be asked about it, so each of its calls is made
4,000 times ahead of the one that is printed. A third of them have to run native
code in their fifth run, whatever the seeds. Some lose what was compiled of
them: a compiler that is asked again reads that in the profile, and where its
answer is empty the entry goes, and the runs after it find none.

Before it compares anything the suite leaves four hot scripts of its own to warm
themselves, one for each way there is to that, and holds its own rows to
made-up runs that differ in the fifth run alone. Before it compares anything the suite warms a script of
its own, with a loop and a typed function, and reads its stats line,
so a cig without the command, a compiler that is not found, or one
with no typed entries stops the run at once.

**Native code that comes while a script runs** (`DIFF_LATE`). A run that goes
on gets its machine code before it ends (otmof-ops/cig-script's decision
0015), wherever it is by then: its frames go over in the middle of a loop, a
call or a `try`. Wherever the warmed way runs, each script is therefore also run
with a body for every function that comes at a step of the suite's choosing: 1,
2, 3, 5, 8 and so on, until the run is over before it. It does so once with a
body made from no profile and once from the script's own, whose guesses every
way in checks first; and once more with a step budget that ends right after.
In one more run a second build comes at each of those steps, to frames that are
in the first since the step before it: in calls, and in functions that a builtin
calls back.
Machine code also leaves and is gone back to (cig-script's decision 0017): the
same numbers are how many steps a body is given at a time, and how long the
turns are in which a run tries its functions with and without their code, or
gives one up. Each run is held to the tree-walker: output, exit status, files,
record and journal. A script counts under `[late]` in `tests/differential.toml`
when one of its runs counted steps in machine code after it came, and when one
gave a function up. `DIFF_LATE=all` has it
come at each of the first 300 steps, which a night does (`fuzz.yml`): that is at
every turn of every loop there is in them. `DIFF_LATE=0` leaves these rows out.
To see that they see something, six faults were put into cig's hand-over one at
a time: five are noticed by these rows alone, and the sixth by the suite's own
check too.

**Side by side** (`DIFF_JOBS=<n>`). The suite compares that many cases
at once: unset, one for each core; `DIFF_JOBS=1`, one after another.
Each case works in a folder of its own, with its own home, so cases
share nothing. The log does not depend on the number: a case's rows
stay together and cases print in the order the suite lists them, so
two runs differ only in the seconds of the last line. The suite checks
that ordering on itself before it compares anything, and CI runs
CigScript's examples at one case and at four and holds the two logs to
each other. One case runs with nothing beside it,
`examples/shell-out.cig`: it gives a program of the machine's own five
seconds, and a busy machine must not decide a row. A command the suite
has to stop at its 180 second limit is a difference, whatever the
other side did.

**A night's random programs** (`DIFF_MINUTES=<n>`). There are more kinds of
them than a night has time for by the hundred. So each kind has its turn, one
program of each and then the next one of each, and after `n` minutes no new
one is begun. The log says how many were, of how many kinds, and a kind that
had none is an error. Whatever differs is still cut down to the smallest
program that does, however long that takes.

## Fuzzing

The compiler is the first reader of code that may come from someone
else, so its front end is fuzzed ([#16](https://github.com/otmof-ops/cig-compile/issues/16)). The four targets live in
`src/fuzz.rs`:

- `parse` — any text into the parser.
- `check` — a parsed program into the checker.
- `lower` — a program the checker accepts lowers to IR that verifies
  through every pass.
- `program` — any bytes as a program's trailer.

`fuzz/` holds them for cargo-fuzz, and `.github/workflows/fuzz.yml`
runs each for five minutes a night, seeded with CigScript's own
scripts. `tests/fuzz_smoke.rs` drives the same bodies on stable over
a fixed sample on every test run.

Every target runs on the same 256 MB stack the compiler's main thread
is given, so a script nested deeper than the parser allows is refused
(`E208`), never a stack overflow.

## Pinning a new cig

cigcompile pins exactly one cig version (`Cargo.toml`'s `cigscript`
tag). Bumping it is three steps and a run:

1. **`Cargo.toml`** — change the `cigscript` tag to the new one and
   run `cargo update` so the lockfile picks the new hashes.
2. **`ci/digests.sh`** — run `bash ci/digests.sh v<new tag> >
   src/digests.rs`. The script reads the release's `.sha256` files
   and its Linux x86-64 asset through `gh release download` and writes
   the Rust table and `STAGES`, formatted as `cargo fmt` leaves them.
   The test `the_digests_are_for_the_pinned_cig` holds the file's
   version to `cigscript::VERSION`, so a mismatch fails `cargo test`.
3. **`ci/gen-third-party.py`** — regenerate `THIRD-PARTY-NOTICES.md`
   from the lockfile.
4. **The differential suite** — run it against a checkout of the new
   tag:
   ```sh
   CIGSCRIPT_SRC=../cig-script cargo test --release --test differential
   ```
   A single byte of difference anywhere fails the build.

Then CI builds for five machines and runs the whole suite there too.
A release goes out only when every machine and the differential
suite agree.

## The crates

Today cigcompile depends on `cigscript` as a git dependency, pinned
to a tag. That brings the parser, the checker, the kernel, the
diagnostics and the standard library in as one crate, which keeps the
compiler simple at the cost of linking all of cig into the output.
[#1](https://github.com/otmof-ops/cig-compile/issues/1) is the crate split that lets stage B's runtime be only what a
program uses — the smaller runtime #36 and #14 are aiming at.

The bytecode lowering is always built: it needs the cigscript that
carries the VM and re-exports its format crate (`cig_bytecode`), as cig
does from 1.22.0.

## The launcher

There is no launcher: `cigcompile` and `cig-runtime` are both built
as `[[bin]]` targets of the same crate, so `cargo build --release`
produces both. `cig-runtime` is `cig` of the pinned version, linked
the way cargo links it on this machine; a build that wants to ship
cig-runtime beside cigcompile as a static Linux runtime builds it
for the musl target, as the README says. Such a one is what cig's own
release is: it begins with cig's instructions (cig-script's decision
0026), has its heap, its copies and its comparisons, and ends as cig
does. What a program takes to start is the same with either.

`cig-cherry` is a third `[[bin]]`, and it is not part of building a
program: it is the code generator behind a command line, for cig to
start. Its source (`src/bin/cig-cherry.rs`) reads the command line and
its input. For `bodies` it has cig's own parser and verifier accept a
module and calls `cig_codegen::body_section`, which is where a verified
module becomes a section's bytes. For `entries` it parses, checks and
lowers a script's text with cig's own front end and calls
`cig_codegen::script_section`, the function `cigcompile build --stage c`
calls for the same work, so a compiled program's section and `entries`'
answer cannot drift apart. With `--profile` it cuts the profile from
the end of standard input, reads it with `cig-native`'s reader, holds
it to the module's hash, and calls the same two functions with it
(`body_section_from`, `script_section_from`; with no profile they are
the two above). It shares nothing else with `cigcompile
build` ([its command line](commands.md#cig-cherry)).

## The steps that machine code counts

A body whose guesses fail too often is given up, and the run goes on as
bytecode. What it prints is right, so no comparison sees it, and only a clock
would say that the program has become slower. But a run has the same steps
whoever makes its machine code. It can say how many of them machine code
counted, and how many ways into that code were closed for the rest of the run.
`tests/steps.rs` holds both numbers to a table (`tests/steps.tsv`), for whole
programs: CigScript's ports of Are We Fast Yet and its `bench/compute`.

```sh
CIGSCRIPT_SRC=../cig-script cargo test --release --test steps
```

It fails where a number has moved by more than a hundredth, up or down. A
change that means to move one puts the new ones in with `CIG_STEPS=write`.

The table has the bytes of each program's machine code as well, for x86-64: more
than anybody needs is work for whoever compiles and starts a program, and nothing
else says so. A program may move by a tenth, and all of them together by a
twentieth. Beyond that the test names the function that grew most.

**A script's own runs have a table, too** (`tests/runs.tsv`). They get their machine
code from a profile, and the next build from what that code lost. If a body leaves in
every turn for something that no build can know, each build loses, and in the end the
function has no machine code. A compiled program never shows that. So each of these
programs runs four times in one home, and the compiler is asked behind each run. The
table has how many steps the fourth run does in machine code. That may go up, and not
down. The loops of `tests/loops.txt`, which do one thing each, have to come to machine
code that way as well.

## The CigarScript comparison

`cigar run` is the reference for a `.cigar` file, as `cig run` is for a
script. `tests/cigar_corpus.rs` runs every program of a cigar-script
checkout under `cigar run` and as the program `cigcompile build --stage c`
makes of it, and fails on any difference:

```sh
(cd ../cigar-script && cargo build --release --bin cigar)
CIGARSCRIPT_SRC=../cigar-script cargo test --release --test cigar_corpus
```

- **The programs:** the checkout's `tests/corpus/run` and
  `tests/corpus/runtime` (a case with modules is its folder), the files of
  `tests/corpus/check`, which the check refuses, every `.cig`
  and `.cigar` file under `tests/fixtures` and `bench/fixtures`, the
  benchmarks' generated programs of 100 and 1,000 lines (where `python3`
  runs their generator), and the burn programs in `tests/cigar_corpus/`.
- **The strengths:** the one the file declares, and for a mild `.cigar`
  file also `--strength medium` and `--strength full`.
- **The builds:** `--backend flint` and `--backend cranelift`, each as a build
  makes the program and with a body for every function
  (`CIGCOMPILE_BODIES=every`). Programs this short seldom have a loop that
  pays, so the first is mostly the stage `b` program; the second runs each
  back end's code for every function.
- **What is held:** standard output, standard error as each side wrote it
  (a side's temporary folder, run ids and times apart), the exit code and the
  files in the work folder, after every step. A burn program is run dry, run, and unburned
  with `cig unburn`, and the journals the runs left are held too, with the
  sha256 of the script each record names: both sides ran the same lowered
  text.
- **A step is a check and a run on both sides.** `cigar run` checks the
  file, says its warnings and runs it; the other side is `cigcompile build`
  (which says the same warnings, on every build) and then the program. A
  file `cigar run` refuses is held to the build's refusal.

A run-time error's place is the file's as written on both sides: the program
of a medium or full file carries the file and the lowering's map of it
(section `written`, cig-script's decision 0021), and so does the program
`cigar run` builds, and each shows the place by itself. The test counts the
rows whose program showed one and holds them to a floor.

**A declared type that lies.** A stage `c` program of a `.cigar` file is
compiled from guesses of what the file declares (decision 0022), and the test
holds that a guess is never relied on:

- every row is run with those guesses in its code, and the test counts the
  rows that have some, the ones whose runs entered native code and kept every
  way into it, and the ones that gave a way in back to the bytecode;
- every program with a guess is built a second time **from types that all
  lie**: each row of what cigar's checker knows turned into another type
  (`cigcompile::declared::lying`), the module's native code compiled again
  from those, and the program made again around it. That goes through the
  library; the product has no switch for it. Such a program is held to
  `cigar run` like any other, and a row counts only where the lies changed
  its code;
- six programs written for it are among the cases
  (`tests/cigar_corpus/typed-*`): a text put into a `List<Int>` by a function
  with untyped parameters in the middle of the typed loop, a record's field
  changed the same way, a function handed another type through a value, the
  same inside a small function written where a loop calls it, in the middle
  of a burn (which is rolled back, and the journals are held), and a typed
  loop of 3,000 turns whose types are true, for the build from lies.

The floors: rows compiled from a guess, and rows built again from lies. How
many rows gave a way into their native code back to the bytecode is counted
and said, with no floor: in programs this short none does, lying or not.

One thing `cigar` says is not a compiled program's, and the test reads it
out by name: the hints `cigar` gives a `.cig` file about strength medium. A
`.cig` script is checked as `cig check` checks it.

The test counts its rows, the rows whose program ran, and the rows whose
program has native code from each back end, and holds each to a floor, so
that a wrong folder or a compiler that made no machine code cannot pass.
Without `CIGARSCRIPT_SRC` it says that it compared nothing and passes; with
it and no `cigar` (`CIGAR_BIN`, or the checkout's `target/`) it fails.
`CIGAR_FILTER=<text>` compares the cases whose name holds it, `CIGAR_JOBS`
says how many at once (four).

## The tests

`tests/` holds the end-to-end suite as ordinary Rust tests, plus the
differential one that reports itself (`harness = false` in
`Cargo.toml`). A unit test for any passes, writers and readers lives
beside its module in `src/`.

The speed gates are `cigcompile bench`'s, and each keeps what decides
apart from what runs: `src/bench.rs` runs programs and hands over
samples, `src/benchgate.rs` holds a pull request to `main`
([benchmarks](BENCHMARKS.md#the-gates)), and `src/autogate.rs` holds
what a user gets to the best way cig has (otmof-ops/cig-script#339).
That last one, `bench --auto`, times three paths a user must ask for
(the VM from a kept module, `cig run` after `cig cherry warm`, a stage
`c` program) beside `cig run` after a few runs and the program of a
plain `cigcompile build`, all on one cig, a program's sides run by run
in turn. A user side over 1.05 of the best path, by its median and by
a Mann-Whitney test of the samples, is a gap, and a gap passes only
while a row of `bench/auto.toml` names its cause and the most it may
be; a row says which cig version and which built stage it is true of,
and fails the run when it no longer is. Noise excuses a gap only where
the samples overlap, and a run noise decided says that it decided
nothing. `.github/workflows/auto-gate.yml` runs it on x86-64 and
aarch64 on a musl build of this tree, as a release is built, with the
pinned cig, built as its own release is, beside the compiler, where a
plain build finds it: a fast subset on a pull request that changes more
than the docs, the whole set nightly, and cig's release nightly and when
the pin changes. Only this repository builds cig, `cig-cherry` and
`cigcompile` together.
It fails a pull request there. [Commands](commands.md#cigcompile-bench)
has the sides, the verdicts and the file.

## Where a start goes

A program is cig, so its start is cig's start plus a payload lookup:
the tail of the file read, the trailer parsed, the record and table
read and their head sha256 checked; then, at stage `b`, the bytecode
read, parsed, verified and loaded, and at stage `a` the script read and
parsed. On
Linux the whole thing is about 5 ms for `hello` on this machine; the
first 1.6 ms is spawning the process, the rest is cig starting and
the script's one line of work. The budget tracked in [#14](https://github.com/otmof-ops/cig-compile/issues/14) is 5 ms at
stage A, 3 ms at stage C and 2 ms at stage D.

The size today is cig's: about 13 MB on Linux, 8 MB on macOS, with
the payload a few hundred bytes. Stage B and the crate split ([#1](https://github.com/otmof-ops/cig-compile/issues/1))
are what take size and start-up down together; see the
[roadmap](roadmap.md).
