# 0022: Declared types are guesses that are checked

<!-- SPDX-License-Identifier: CC-BY-4.0 -->

**Status:** built, 2026-12-26 (otmof-ops/cig-script#339, step C3; #34, S5). It is safe: no program's answer changes. It is not yet a gain: see "What it gives". It adds to [0010](0010-guesses-in-the-generator.md) and changes nothing of it. The section's place in a program is cig-script's (`docs/PROGRAMS.md`), and the rows are cigar-script's (`prepare::Prepared::types`).

## Context

A program that `cigcompile build` makes has no runs behind it, so its machine code does not know what a list's element or a record's field is, and asks at each use. Warmed from a profile, the same programs run faster (measured 2026-12-25 on 42 programs: 0.94 of the built one's cycles on average, 0.62 for spectral, 0.70 for nbody). A `.cigar` file says those types. cigar checked them and lowered them away.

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

A profile a run recorded has a record wherever a run came, and the generator reads things from a record that is missing. A profile of declared types has a record only where types are declared, so each such reading was looked at (2026-12-26). The build compiles from a declared profile through an entry point of its own, `cig_codegen::script_section_declared`: every function is planned as with no profile, and the records are compiled into that plan as guesses.

| where | what it takes from a missing record | under a declared profile |
|---|---|---|
| `calls.rs`, a division's quotient | no recorded reader, so it is what the function gives back, and has the caller's type | wrong: `x / 2 + 1` has no record where nobody declared `x`. `is_given` asks now whether a `ret` hands the quotient on. spectral lost its native code to this |
| `body.rs`, `meets_others` (a field's form, decision 0020) | with a profile at hand, a field with no record met one shape or none: it gets no look for earlier shapes, which a field in a loop gets with no profile | wrong: a declared profile has no field record at all. Off for a declared profile |
| `body.rs` to `plan.rs`, `Asked::seen` | a profile is at hand, so the module's runs are known, and a call in a function's straight code is written in place | wrong: nothing declared says how often anything runs. The typed ports had four bodies more than the untyped. Off for a declared profile |
| `guess.rs`, the webs: a read with no record joins nothing | an unrecorded reader takes any value | right: a held register is compared where it is made, and an unrecorded reader reads that same value |
| `guess.rs`, `held_webs`: each guarded definition must reach a recorded read on every way | else the web is not held | right, and costs speed only: with fewer records fewer registers are held |
| `guess.rs` `pair`, `given`, `negated`, `indexed`; `plan.rs` `told` | no record, no guess, nothing told | right |
| `splice.rs`, a call through a value | no call record, so it is not written for the callees a run saw | right: nothing is concluded |
| `marks.rs` | no mark, nothing taken away | right |
| `paths.rs` | reads no record | |
| `pays.rs` (the adaptive tier's weighing, never the build's) | a loop with no sample has no volume and does not pay | would be wrong for a declared profile, which the build never hands it |

The test for the two that were turned off is `a_declared_profile_says_nothing_where_it_has_no_record` (`src/declared.rs`): where no compiled function has a record, the section compiled as declared is the one no profile gives, byte for byte, and the same records read as a run's change the code.

### 5. A check that is written out is a compare of a tag (`crates/cig-codegen/src/names.rs`)

CigarScript leaves out every check its checker has proven. What is left stands where a value nobody proved meets a type, and is written out as CigScript: `if not (type_of(n) == "int") { cough ... }`, with an `or` for a `Float` and for a value that may be null. As bytecode that is a `callb` of `type_of`, which makes a text, and a comparison of that text with a constant one. The runtime ran each, and a body stored every register it held for it.

What `type_of` gives is a function of the value's tag alone (`Value::type_name` in cig; a function of the script and a builtin have one name). So:

- **A check** is a `callb` of cig's `type_of` with one argument, and at once behind it the comparison of its result with a text: an `eqk` with a text constant, or an `eqj` or a `nej` with a register that holds one. That register is loaded between the two, or every write of it that reaches the comparison is a load of a text with the same name (a loop's constants are loaded once in front of it). Nothing reads the name afterwards.
- **The comparison is a compare of the argument's tag** with the tags of that name: one compare, two for `function`, none where the argument's type is known. It reads neither the name nor the text, so it is the bytecode's answer whoever ran the instructions in front of it. The argument counts as read there (`live.rs`), so a register held on a guess is compared at every way into the body that lies before it.
- **The `callb`, and a load between the two, are left out** where the whole check is machine code in one block. Their registers keep what they held, which nobody reads. The bytecode is what it was, and the plan answers an instruction at a time: where it gives part of a check to the interpreter, the instructions in front are the runtime's as before.
- **Nothing in a check fails.** A body is entered and left at an instruction. The one way out is in front of the check's first instruction with nothing written (an `eqk` whose register the runtime cannot free, which it can for every register a check may name), and the bytecode runs all of it from there. No `steps` lies inside a check, so the steps counted are what they were.
- **A small function with a check goes in line** (`calls.rs`, decision 0017). Where a call's arguments have types the check comes to a constant, the type pass follows the one way it goes, and the `cough` behind the other is not part of the function as the call runs it. A call whose argument fails the check for certain is made as a call, and the VM raises.
- **A script's own `type_of` is not touched.** The lowering writes a `callb` only for a name that no scope of the script has; a function or a variable of that name is called by `callf` or `call`.

A check in a loop asked the runtime three times a turn before (the text made, the text loaded, the two compared), and a loop with one seldom paid as machine code. Now it is a load of a byte and a compare.

## What it gives

Measured 2026-12-26 on six programs of `bench/typed/` (`perf stat` on one performance core, user-mode cycles, five runs, the median; rustc 1.99.1, a release build without LTO). Each column is cycles over the `.cig` file's own built program.

| program | `.cigar`, no types | `.cigar`, types | checks out, no types | checks out, types |
|---|---|---|---|---|
| nbody | 6.95 | 6.68 | 4.98 | 4.67 |
| spectral | 55.8 | 56.8 | 1.05 | **9.50** |
| fannkuch | 7.24 | 7.08 | 1.01 | 0.90 |
| sieve | 1.02 | 1.02 | 1.01 | 1.01 |
| mandel | 56.1 | 55.9 | 1.05 | 1.05 |
| records | does not finish | does not finish | 3.21 | 3.46 |

- **As a `.cigar` file lowers today, the guesses change nothing that can be measured** (0.96 to 1.02 of the same program without them). What a typed function costs is its own checks: each typed parameter, result and binding is checked where it is, a list element by element, at every call. `records.cigar` (a list of 1,000 records handed to a function 2,000 times) uses up the step budget on those checks alone and stops.
- **With those checks taken out by hand** (`tests/typed_bench.rs` blanks them in the lowered text), which is what the types give once the checks have moved to where an untyped value meets a type: fannkuch 0.89 of the same program without the types, nbody 0.94, records 1.08, sieve and mandel 1.00 (nothing in them is guessed: the generator proves their types itself).
- **spectral is 9 times slower with the types than without**, and this is not understood. The program is right; its native code is given up: six ways into it are closed by the runtime's give-up rule, and it runs on the bytecode (1,292 steps in machine code against 1,616,660 without the types). Every record the profile holds for it is true at run time (the harness prints them). So it is not a type that lies: it is something in what the generator compiles from a profile that holds these records and no others. Until that is found, the types are not a gain for a program of this shape, and a build that compiles from them by default is a risk the day the checks move.
- A program with something guessed is 38 to 46 kB larger of 25 MB. A build takes as long (0.3 to 0.7 s for these).

**Not measured:** what trusting the checker would give (the same builds with the compares of these guesses left out). It needs a change inside the generator's body emitter, and was not made.

## What was considered

- **Trust the checker and compile without compares.** One value through an `Any` would then be read as what it is not. #339 rules it out, and nothing here measures what it would save.
- **A new kind of fact in the generator** ("declared", beside "proven" and "guessed"). The profile already is that, and every path a guess takes is tested as a profile's.
- **Keep the rows in the program and derive the profile in `verify`.** The rows are of the text; the profile is of the module, which is what the code was compiled from.

## How it is held

- `tests/cigar_corpus.rs`: every program of the comparison runs with the guesses in its code, held to `cigar run`; every program with a guess is built a second time from types that all lie (`declared::lying`), through the library, and held the same; five by-hand programs lie at run time (a text in a `List<Int>`, a record's field changed, a function handed another type, in a loop, in a function in place, in the middle of a burn), and a sixth is a typed loop of 3,000 turns for the build from lies. Counted 2026-12-26: 964 rows of 226 programs, 0 differ; 74 rows compiled from a guess, all of which ran native code and kept every way into it; 60 rows built from lies, none of which differ.
- `src/declared.rs`: rows to records, rows that lie, rows one character off, texts and maps, a checked binding.
- `tests/cigar.rs`: the build, the record, the section, `verify`, and a changed byte of the section.
- cigar-script's `src/typeck/known.rs`: every row of its corpus is the text it says.

## What would undo it

Finding that spectral's shape is common, or that the compares cost what the guesses win. The section is not required and the switch is one variable: a build without the guesses is the program its lowered text alone gives.
