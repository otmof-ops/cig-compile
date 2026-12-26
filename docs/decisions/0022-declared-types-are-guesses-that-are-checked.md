# 0022: Declared types are guesses that are checked

<!-- SPDX-License-Identifier: CC-BY-4.0 -->

**Status:** built, 2026-12-26 (otmof-ops/cig-script#339, steps C2 and C3; #34, S5). No program's answer changes and none executes more instructions for its types; of twenty-two, two take 1.2 and 1.3% more cycles: see "What it gives". It adds to [0010](0010-guesses-in-the-generator.md) and changes nothing of it. The section's place in a program is cig-script's (`docs/PROGRAMS.md`), and the rows are cigar-script's (`prepare::Prepared::types`).

## Context

A program that `cigcompile build` makes has no runs behind it, so its machine code does not know what a list's element or a record's field is, and asks at each use. Warmed from a profile, the same programs run faster (measured 2026-12-25 on 42 programs: 0.94 of the built one's cycles on average, 0.62 for spectral, 0.70 for nbody). A `.cigar` file says those types. cigar checks them and lowers them away.

A declared type is not a fact about a run. Mild code can put a text into a `List<Int>` through an untyped function, a value can come in through an `Any`, and a checker can be wrong. #339 asks that "a declared type that lies is caught at the boundary, never trusted".

## The decision

### 1. A declared type is a guess, taken the one way a guess is taken

The generator has one way to take a type it did not prove: an operand record of a profile (decision 0010). From it, it compiles a site for the tags the record names behind a compare, and holds a register on a tag once its value was compared where it is made; a value of another tag goes on in the bytecode at that instruction, with its result as it was. So what is declared is written as a profile, and nothing in the generator learned a new thing.

### 2. From rows to records (`src/declared.rs`)

cigar's checker gives a row for each expression and each declared name it has a type for, by its place in the text that is compiled, for the types a value's tag says: Int, Float, Bool, Text, List, Map. For each function of the module:

- an instruction's place is its row of the line table. An instruction that makes a value nobody proved (`getindex`, `getfield`, `getup`, a call, `iternext`) takes the tag of the row whose place is exactly its own; a parameter's row is of one of the function's first registers;
- the generator's own type pass says what follows for numbers and booleans, with those as its seeds; a small pass follows texts, lists and maps through copies;
- an operand site both of whose operands have a tag, one of them at least from a declaration, gets a record.

A row that matches nothing is not used. A place that is not sure has no record: that costs speed and nothing else.

### 3. The program carries what was guessed

`verify` compiles a program again and must get the same bytes, and it has only the program. So the profile is a section of its own, `guesses`: the profile's bytes as `cig-native` writes them, not required, never read by a runtime. The record says `guessed`, how many functions have a body the profile holds a record of, and `cigcompile build --json` says the same (`native.guessed`). Where no such function has a body, the section is compiled with no profile and the program carries none.

`CIGCOMPILE_DECLARED=0` builds without the guesses. It is for the compiler's own tests and measurements, beside `CIGCOMPILE_BODIES`.

### 4. A declared profile is not a run's

A profile a run recorded has a record wherever a run came, and the generator reads things from a record that is missing. A profile of declared types has a record only where types are declared. So the build compiles from a declared profile through an entry point of its own, `cig_codegen::script_section_declared`: every function is planned as with no profile, and the records are compiled into that plan as guesses. Every place that reads a record:

| where | what a run's profile says by a missing record | under a declared profile |
|---|---|---|
| `calls.rs`, a division's quotient | with no recorded reader it is what the function gives back, and has the caller's type | not taken from the missing record: `is_given` asks whether a `ret` hands the quotient on. `x / 2 + 1` has no record where nobody declared `x` |
| `body.rs`, `meets_others` (a field's form, decision 0020) | a field with no record met one shape or none, and gets no look for earlier shapes | not taken: a declared profile has no field record at all, and a field in a loop gets the look it has with no profile |
| `body.rs` to `plan.rs`, `Asked::seen` | the module's runs are known, and a call in a function's straight code is written in place | not taken: nothing declared says how often anything runs. But for a function it has a record in (`Stands::told`, below) |
| `guess.rs`, the webs: a read with no record joins nothing | an unrecorded reader takes any value | the same, and right: a held register is compared where it is made, and an unrecorded reader reads that same value |
| `guess.rs`, `held_webs`: each guarded definition must reach a recorded read on every way | else the web is not held | the same. It costs speed only: with fewer records fewer registers are held |
| `guess.rs` `pair`, `given`, `negated`, `indexed`; `plan.rs` `told` | no record, no guess, nothing told | the same |
| `splice.rs`, a call through a value | no call record, so it is not written for the callees a run saw | the same: nothing is concluded |
| `marks.rs` | no mark, nothing taken away | the same |
| `paths.rs` | reads no record | |
| `pays.rs` (the adaptive tier's weighing, never the build's) | a loop with no sample has no volume and does not pay | never handed a declared profile |

**A function with a record keeps its line's calls in place** (cig-compile#171). Turned off whole, the third row left a typed program's hot functions on bytecode. A ray tracer's `hit` is 49 instructions of straight code with three calls of functions on records, each weighed at 213 to 242 in place against 354 to 384 left, and each was turned back into a carried call because no run was seen. A declared record doesn't say how often a function runs, and doesn't have to: it says what the function and its callees are compiled from, which is what a call's weight in place is made of. So `Stands::told` is `frames.declared && !sites.is_empty()`, and a line keeps its `Placed` calls where `seen` or `told`. A function the profile has no record in stands as with no profile, which is the case this section guards. Measured on the 47 programs of `docs/research/data/plan-costs` ("Measured on 2026-12-26"): ray-tracer takes 0.659 of the instructions it took and 0.777 of the cycles, with 89,760 bytes more machine code; `json` has 1,824 bytes more and is level; the six typed ports, the compute programs and cigo are the same programs byte for byte.

`a_declared_profile_says_nothing_where_it_has_no_record` (`src/declared.rs`) holds the three that are not taken: where no compiled function has a record, the section compiled as declared is the one no profile gives, byte for byte, and the same records read as a run's change the code.

### 5. A check that is written out is a compare of a tag (`crates/cig-codegen/src/names.rs`)

CigarScript leaves out every check its checker has proven. What is left stands where a value nobody proved meets a type, and is written out as CigScript: `if not (type_of(n) == "int") { cough ... }`, with an `or` for a `Float` and for a value that may be null, and one function for each record and enum that looks at a value's fields the same way. As bytecode that is a `callb` of `type_of`, which makes a text, and a comparison of that text with a constant one: three instructions the runtime would run, each with every held register stored for it.

What `type_of` gives is a function of the value's tag alone (`Value::type_name` in cig; a function of the script and a builtin have one name). So:

- **A check** is a `callb` of cig's `type_of` with one argument, and at once behind it the comparison of its result with a text: an `eqk` with a text constant, or an `eqj` or a `nej` with a register that holds one. That register is loaded between the two, or every write of it that reaches the comparison is a load of a text with the same name (a loop's constants are loaded once in front of it). Nothing reads the name afterwards.
- **The comparison is a compare of the argument's tag** with the tags of that name: one compare, and none where the argument's type is known. It reads neither the name nor the text, so it is the bytecode's answer whoever ran the instructions in front of it. The argument counts as read there (`live.rs`), so a register held on a guess is compared at every way into the body that lies before it.
- **The `callb`, and a load between the two, are left out** where the whole check is machine code in one block. Their registers keep what they held, which nobody reads. The bytecode is what it was, and the plan answers an instruction at a time: where it gives part of a check to the interpreter, the instructions in front are the runtime's.
- **Nothing in a check fails.** A body is entered and left at an instruction. The one way out is in front of the check's first instruction with nothing written (an `eqk` whose register the runtime cannot free, which it can for every register a check may name), and the bytecode runs all of it from there. No `steps` lies inside a check, so the steps counted are the bytecode's.
- **A small function with a check goes in line** (`calls.rs`, decision 0017). Where a call's arguments have types the check comes to a constant, the type pass follows the one way it goes, and the `cough` behind the other is not part of the function as the call runs it. A call whose argument fails the check for certain is made as a call, and the VM raises.
- **A script's own `type_of` is not touched.** The lowering writes a `callb` only for a name that no scope of the script has; a function or a variable of that name is called by `callf` or `call`.

A check in a loop is a load of a byte and a compare.

### 6. A declared type stays a guess

The other way to use a declared type is to believe it and leave the compare out. That was built once, to be measured, and not kept: with a switch that no product code has, the generator left out every compare of a tag that a declared type had given (an operand's guard, the compare of a result held on a guess, and the compare of a register read back from the frame as a guessed type), and the twenty-two programs below were run with it and without. Measured 2026-12-26, on the commits before this pull request took main in and with cigar-script c8c27ae: over the twenty-two, the build with the compares left out takes 0.9965 of the cycles of the build with them and 0.9924 of its instructions, in the geometric mean; over the fifteen that have a function compiled from a guess, 0.9929 and 0.9889. The most any program gains is `nbody`, 7.0% of its cycles, and every program printed what it prints. So a declared type is a guess for good: #339's rule costs less than half a percent, and a type that lies costs a compare and never an answer.

## What it gives

Measured 2026-12-26 on one performance core of an Intel Core Ultra 7 255H under `perf stat`: user cycles in millions, the median of nine runs by turns, with the machine instructions in brackets. rustc 1.99.1, a release build without link-time optimization, cig-compile at cdd45a0 with cigar-script a6bb2bb. The six of `bench/typed/` first, then the sixteen of cigar-script's systems set (`bench/systems/programs`) at its small sizes, `regex-redux` and `json` larger (20,000 and 3,000), since theirs run 4 ms.

- **`.cig`**: the script the program is a port of. The sixteen have none: for them it is the file with its written types taken off (the set's `untype.py`), still a `.cigar` file, whose values of no declared type are checked where they meet a record's fields.
- **`.cigar`**: the file as a build makes it.
- **`.cigar`, its types not reaching the back end**: the same file built with `CIGCOMPILE_DECLARED=0`.
- **checks left**: the checks written out in the file's own lowered text, and after the `+` those in the functions cigar writes for its records and enums.

| program | `.cig` | `.cigar` | `.cigar`, its types not reaching the back end | checks left |
|---|---:|---:|---:|---:|
| fannkuch | 31.9 (160.6) | 29.0 (146.9) | 31.8 (161.3) | 0 + 0 |
| mandel | 8.2 (31.4) | 8.5 (32.1) | 8.4 (32.1) | 0 + 0 |
| nbody | 92.6 (460.5) | 64.9 (295.2) | 90.8 (456.2) | 0 + 8 |
| records | 127.4 (740.7) | 127.4 (632.0) | 128.5 (741.9) | 0 + 4 |
| sieve | 27.6 (111.3) | 27.8 (112.0) | 27.7 (112.0) | 0 + 0 |
| spectral | 12.7 (76.7) | 10.1 (59.8) | 12.9 (77.4) | 0 + 0 |
| **the systems set** | | | | |
| hello | 2.8 (2.1) | 2.8 (2.1) | 2.9 (2.1) | 0 + 0 |
| nbody | 1,193 (5,555) | 146.4 (712.8) | 194.0 (1,049) | 0 + 8 |
| spectral-norm | 145.4 (897.4) | 137.9 (850.9) | 144.9 (897.4) | 0 + 0 |
| fannkuch-redux | 178.8 (1,222) | 148.1 (1,045) | 176.6 (1,222) | 0 + 0 |
| mandelbrot | 79.4 (364.5) | 79.3 (364.5) | 79.3 (364.5) | 0 + 0 |
| binary-trees | 500.3 (2,255) | 508.5 (2,255) | 502.0 (2,255) | 0 + 3 |
| fasta | 465.0 (1,997) | 463.0 (1,950) | 464.3 (1,971) | 0 + 0 |
| k-nucleotide | 3,565 (15,723) | 3,566 (15,723) | 3,560 (15,724) | 1 + 0 |
| reverse-complement | 907.3 (3,993) | 914.5 (3,995) | 912.6 (3,995) | 1 + 0 |
| pidigits | 182.8 (982.2) | 64.3 (336.4) | 65.9 (350.5) | 2 + 3 |
| regex-redux | 6,155 (32,258) | 5,920 (29,861) | 5,851 (30,221) | 1 + 4 |
| json | 2,016 (8,858) | 988.2 (4,087) | 985.2 (4,088) | 1 + 12 |
| hashmap | 984.0 (3,909) | 982.9 (3,889) | 992.9 (3,909) | 1 + 11 |
| sort | 244.9 (1,149) | 245.4 (1,149) | 245.0 (1,149) | 0 + 0 |
| ray-tracer | 526.1 (2,702) | 263.1 (1,364) | 261.9 (1,364) | 0 + 7 |
| tail | 1,416 (7,042) | 1,387 (6,996) | 1,408 (7,042) | 0 + 0 |

- **With its types reaching the back end a program takes 0.947 of the cycles and 0.929 of the instructions** of the same build without them, in the geometric mean of the twenty-two, and prints the same. No program executes more instructions for its types (the most is `hello`'s 312 of 2.1 million). The largest gains are `nbody` (0.71, and 0.75 in the systems set), `spectral` (0.78), `fannkuch-redux` (0.84), `fannkuch` (0.91) and `spectral-norm` (0.95).
- **Against the `.cig` they are ports of, the six take 0.90 of the cycles and 0.86 of the instructions.** `mandel` and `sieve`, in which nothing is guessed because the generator proves their types itself, take 1.04 and 1.01 of their `.cig`: a `.cigar` program defines cigar's prelude at its start, 0.7 million instructions.
- **Two programs are over 1% in cycles, and neither executes more instructions.** `binary-trees` takes 1.013 at the same instruction count (17,377 more of 2,255 million): the untyped program by itself moves by 1.4% with where the machine stack begins, and over eight such places the two are 0.999 to 1.017 of one another, 1.007 in the median. `regex-redux` takes 1.012 with 1.2% fewer instructions, and it is slower at every place of the stack (1.008 to 1.018): its typed build has three ways into its machine code closed by the runtime's give-up rule where the untyped build has one. Which of its guesses fail there is open.
- **`records` saves 15% of its instructions and no time.** Both builds ask the runtime twice in a turn of its loop, for the loop's item and for where that map's values lie, and the turn waits for those; the typed loop spends in the processor's front end what it saves in instructions (29% of its slots, against 17%).
- **The checks left.** The file's own text has none in the six. In the sixteen it has one where a file's text is read (`k-nucleotide`, `reverse-complement`, `regex-redux`, `json`), one in `hashmap`'s loop and two in `pidigits`' loops; the rest stand in the functions cigar writes for the records and enums of a file, which run where a value nobody proved meets one. Each is a compare of a tag (section 5).

## The gates for `.cigar` programs

#339's step C2 asks that the gates a back end passes for CigScript (decision [0016](0016-our-own-on-x86-64.md), and for aarch64 [0011](0011-our-own-back-end.md), section 9) are recorded for `.cigar` builds beside them. A `.cigar` file has one way into the back end: it is lowered to what a script is and goes on from there, with its declared types as a profile. So the gates are the same four, asked of `.cigar` programs. The timings are of GitHub's machines on 2026-12-26, a Xeon Platinum 8573C and a Neoverse V3, by `.github/workflows/back-end-gate.yml`.

### Correct

`tests/cigar_corpus.rs` holds every program of the pinned cigar-script checkout to `cigar run`: its corpora, its fixtures, the programs generated from them, and the burn programs here. Each is built with both back ends, as a build chooses the bodies and with a body for every function, and every program with a guess a second time from types that all lie. Counted here, 2026-12-26, with cigar-script a6bb2bb: 1,560 rows of 355 programs, and none differs. 252 programs ran on both sides in each of the four builds, 248 of them with native code as a build chooses the bodies and 250 with a body for every function, for either back end; 412 rows are of files that both sides refuse in the same words; 654 showed a run-time error's place from the map the program carries. 156 rows were compiled from a guess of a declared type, and every one ran native code and kept every way into it; 140 were built again from types that all lie, and every one kept every way in.

CI does the same on an x86-64 and an ARM machine for every pull request (`ci.yml`, the legs `cigar`).

A file that only the tree-walker runs (a name read before its declaration) is refused as a stage c program and built as the stage a program it can be, which is held to `cigar run` the same; there are two such programs, counted in a line of their own, and one more fails the test. The differential suite holds the checks of section 5 on every row it has (`tests/corpus/through/type-names.cig` and `type-names-own.cig`), with both back ends, checked and audited bodies, and profiles that lie.

### Fast

`ci/back-ends.py`, the `.cigar` set: the six of `bench/typed/` and the sixteen of the systems set, each at a size that takes 20 to 200 ms, as built programs of both back ends by turns over twelve paths, a Mann-Whitney test, slower or faster at p < 0.01 and 2% of the median. 1.00 is Cranelift.

| | programs | faster | same | slower | mean |
|---|---:|---:|---:|---:|---:|
| x86-64, `.cigar` programs, built | 21 | 6 | 14 | 1 | 0.984 |
| aarch64, `.cigar` programs, built | 21 | 10 | 10 | 1 | 0.961 |

The best is `fannkuch-redux`, 0.84 on x86-64 and 0.81 on aarch64. **The slower one is `records` on x86-64 (1.19) and the set's `nbody` on aarch64 (1.11)**, each on every one of the twelve paths. `nbody`'s is the one decision 0011, section 9 names: variables that live for a few instructions go through the stack. `records` is open.

And against the same program without its types, which is what C3 adds: the table of "What it gives".

### Quick to compile

`cig-cherry` from the text a `.cigar` file lowers to (read out of the program built of it) to the section, our own of Cranelift's, and what part of a whole `cigcompile build` of the file the generator is (the file checked, lowered, compiled and written as a program):

| | the bodies the plan picks | a body for every function | bytes of code, the plan's | the generator's part of a build |
|---|---:|---:|---:|---:|
| x86-64, 21 `.cigar` programs | 0.71 | 0.50 | 0.63 | 0.25 |
| aarch64, 21 `.cigar` programs | 0.65 | 0.39 | 0.82 | 0.23 |

A build takes 70 to 112 ms on the x86-64 machine and 44 to 71 on the ARM one. The generator's part (`cig-cherry` from the lowered text, which reads and lowers that text too) is 0.16 to 0.41 of it; in the build that was taken apart (`build --timings` of the set's `nbody`) writing the program of 25 MB is the largest part, 46%.

### Complete

Nothing a `.cigar` program needs of a back end is another thing than a script needs: [the list](../what-a-back-end-emits.md) is the same list. What is counted beside it is how many of the programs get machine code at all, and which do not: `ci/back-ends.py` names every program it left out, with the reason. 21 of the 22 are compared, on both machines, each with machine code of both back ends. `hello` is left out: it takes no size, and a run of it is a program's start. The set's two library twins (`json-lib`, `regex-redux-lib`) are none of the sixteen and are named as left out too.

## What was considered

- **Trust the checker and compile without compares.** One value through an `Any` would then be read as what it is not. #339 rules it out, and section 6 has what it would save.
- **A new kind of fact in the generator** ("declared", beside "proven" and "guessed"). The profile already is that, and every path a guess takes is tested as a profile's.
- **Keep the rows in the program and derive the profile in `verify`.** The rows are of the text; the profile is of the module, which is what the code was compiled from.
- **Rewrite the bytecode of a check** into an instruction of its own. The bytecode is cig-script's, a body is left in the middle of a function, and the interpreter has to find what it expects there. Section 5 leaves it as it is and reads the tag.

## How it is held

- `tests/cigar_corpus.rs`: every program of the comparison runs with the guesses in its code, held to `cigar run`; every program with a guess is built a second time from types that all lie (`declared::lying`), through the library, and held the same; five by-hand programs lie at run time (a text in a `List<Int>`, a record's field changed, a function handed another type, in a loop, in a function in place, in the middle of a burn), and a sixth is a typed loop of 3,000 turns for the build from lies. The counts are under "Correct".
- `src/declared.rs`: rows to records, rows that lie, rows one character off, texts and maps, a checked binding, and a declared profile that says nothing where it has no record.
- `tests/cigar.rs`: the build, the record, the section, `verify`, and a changed byte of the section.
- `crates/cig-codegen`: `names.rs` (cig's table of names held to `Value::type_name`, each shape of a check, a script's own `type_of`, a name that is read again), `calls.rs` (a function with a check is small, and a check is decided by the argument's type), `body.rs` (a check is left out whole or not at all) and `tests/bodies.rs` (every kind of value against sixteen names in five shapes and four modes with the runtime asked for nothing; known types; the leave in front of a check; a function with a check in a loop). Nineteen faults were planted in that code one at a time, and each is caught by one of these tests.
- cigar-script's `src/typeck/known.rs`: every row of its corpus is the text it says.

## What would undo it

A program that is slower with its types than without them by more than a stack's place moves it, or a check that machine code answers otherwise than `type_of` does. The section is not required and the switch is one variable: a build without the guesses is the program its lowered text alone gives.
