# What the plan's figures stand for, measured

The plan (`crates/cig-codegen/src/plan.rs`) decides which instructions of a loop get machine code from a table of costs, `COSTS`. Until this folder the table had only ever been fit: trial figures, the 21 compute programs run whole, the set kept "where no program loses" (decision 0008; pull request #113 for `quick` and `quick_call`). Nothing measured one figure at a time, so when cig's interpreter got faster (cig-script #280 and #286) nothing said which figure had gone stale (cig-compile#117). This folder measures them one statement at a time.

**The counts are machine instructions.** The least of 7 runs repeats to 0.03% from one session to the next on a busy machine; single runs of a program that hashes (`maps`, `words`) spread up to 0.9%, since a map's hashing is seeded a run. The cycles beside them are the least of the same runs: a second opinion, nearer to time, and only as good as the machine was quiet.

**Read a cycles ratio against stage `b`, not against native code off.** The same bytecode runs 2 to 5% fewer cycles from a stage `c` file started with `CIG_NATIVE=0` than from the stage `b` file (`regex-ish`, `words`, `strings`; in instructions the two are 0.2% apart). Why is not known. In instructions either baseline serves.

## What is here

| file | what it is |
|---|---|
| `micro/` | `base.cig`, a loop of 100,000 turns, and twelve copies of it with one statement more in the loop; `empty.cig`, the same with no turn. And four small loops of inline forms that have to keep their machine code under any plan: `addany.cig`, `float.cig`, `sumidx.cig`, `countto.cig` |
| `count.py` | builds each program of a folder at stage `b` and stage `c` and counts it under `perf stat` on one CPU: as stage `b`, as stage `c`, and as the stage `c` program with `CIG_NATIVE=0` |
| `costs.py` | turns the micro programs' rows into what each statement costs a turn, both ways |
| `results/micro-every.tsv` | the rows behind the tables of 2026-12-03 |
| `results/compute-before.tsv`, `compute-after.tsv` | the 21 compute programs of cig-script's `bench/compute` before and after the plan stopped counting the `nop`s after an index instruction (2026-12-03) |
| `results/micro-every-2026-12-20.tsv` | the micro programs counted again, on the runtime of cig-script `86baabd` |
| `results/compute-2026-12-20-before.tsv`, `compute-2026-12-20-after.tsv` | the 21 compute programs before and after the figures were fit again |
| `results/small-2026-12-20.tsv` | the four small loops, both compilers (`base`, `new`) |
| `results/trial-sets-2026-12-20.tsv` | 254 trial sets of `turns`, `quick` and `quick_call` with the pair weighed once: which of the 25 programs each builds differently |
| `micro/callf.cig`, `micro/call-value.cig`, `micro/arith-callf.cig` | a call by index (`callf`), the same call through a function value (`call`), and a loop of nine plain instructions more around a `callf`, as a build makes it |
| `results/micro-callf-2026-12-22.tsv` | the rows behind "Measured on 2026-12-22: a call carried in a stretch" |
| `micro/length.cig`, `micro/length-text.cig`, `micro/float-of.cig` | the length of a list and of a text, and an int made a float: three functions of the runtime that are a few instructions of machine code |
| `results/micro-as-built-2026-12-22-before.tsv`, `micro-as-built-2026-12-22.tsv` | `callf`, `arith-callf` and `call-value` as a build makes them, stage `b` and stage `c`, on both sides of `callf` |
| `results/compute-2026-12-22-before.tsv`, `compute-2026-12-22-after.tsv` | the 25 compute programs, stage `b` and stage `c`, before `callf` (this compiler's base on cig-script `65b7e42`) and with it |
| `results/trial-programs-2026-12-20.tsv` | the counts of the programs those sets build that no build makes now (`spectral` with three bodies, `maps` with both loops native, `regex-ish` and `strings` with none) |
| `micro/view.cig` | `stretch` and `list-get` in one loop: the list read after a stretch, so its elements are asked for again every turn |
| `micro/begin.cig`, `micro/begin-long.cig`, `micro/line-stretch.cig` | a pull that takes a list (so it has no typed entry) with 40 operations, the same with 80, and the first with one instruction of the interpreter's after its first: a body begun at a call and left at the return, as a build makes them |
| `micro/enter.cig` | a call of a one-line pull that has no typed entry: counted with the call carried in a stretch and with the call left to the VM's own loop, where the body returns at the call and is entered again after it |
| `results/micro-every-view-2026-12-22.tsv`, `micro-as-built-terms-2026-12-22.tsv`, `micro-calls-carried-2026-12-22.tsv`, `micro-calls-left-2026-12-22.tsv` | the rows behind "Measured on 2026-12-22: the ways in and out" |
| `results/trial-measured-terms-2026-12-22.tsv` | 36 programs (the 25 compute programs, ten of `micro/`, cigo's script) built with the measured sums in place of the figures, five sets: which build differently, and their counts |
| `micro/str-eq.cig`, `micro/str-lt.cig`, `micro/str-add.cig`, `micro/list-add.cig` | two strings compared for equality, ordered and joined, and two lists joined: forms whose inline test fails at every turn |
| `results/micro-every-2026-12-23.tsv` | the micro programs counted on the runtime of cig-script's tree of 2026-12-23, the four above among them |
| `results/trial-sets-2026-12-23.tsv` | 202 trial sets of `enter`, `turns`, `view`, `begin` and the index forms' estimates: which of 36 programs each builds differently, and which of those run slower or faster |
| `results/trial-cigo-2026-12-23.tsv` | cigo's 13 cases under the 50 sets that were followed: its bodies, their bytes, and each case's count beside stage `b` and today's build |
| `micro/row-get.cig`, `micro/row-set.cig`, `micro/grid-get.cig` | a field of a record in a list, read and written, and a number of a list in a list: the first item owns memory, which no index form covers |
| `results/micro-every-2026-12-23-values-of-16-bytes.tsv`, `micro-rows-2026-12-23.tsv` | the micro programs, and the three above beside their parts, on cig's values of 16 bytes (cig-script `a38ebc3`) |
| `results/volumes-2026-12-23.tsv` | the turns a run that a kept profile gives each loop of 23 cases, beside how often R9's instrumented runtime counted it: as the rule reads them, and as the greatest single `steps` gives them |
| `results/warm-costs-2026-12-23.tsv` | what a warm costs once, counted on `cig-cherry` and on `cig`: a process that compiles nothing, the plan's compile, `--auto`, and `cig cherry warm`, for the same 23 cases |
| `results/auto-choice-2026-12-23.tsv` | 42 cases, one `cig run` each on its bytecode, with the plan's entry and with `--auto`'s, and what `--auto` said, with 16 runs to come in its rule |
| `micro/row-text.cig`, `micro/row-same.cig`, `micro/grid-set.cig`, `micro/grid-row.cig`, `micro/text-char.cig` | a text of a record in a list, a field of one record in every turn, a number stored into a list in a list, the numbers of one row, and a character of a text in a list |
| `programs/` | four ordinary programs that are little else than values inside values: the product of two matrices, the game of life, the longest common part of two sequences, particles as records |
| `results/micro-inside-2026-12-23.tsv`, `programs-inside-2026-12-23.tsv` | the statements and the programs before a value inside a value was read where it lies (`before`) and with it (`now`), and on bytecode |
| `micro/row-add.cig`, `micro/grid-add.cig`, `micro/row-twice.cig` | a number of a record in a list and of a list in a list added to, and two fields of a record that has a name of its own |
| `micro/up-base.cig`, `micro/up-get.cig`, `micro/up-add.cig`, `micro/up-row.cig`, `micro/up-row-twice.cig` | the loop in a function, and in it a captured number read and counted up, and what lies in a captured list read by an access and through a name |
| `results/micro-lent-2026-12-24.tsv`, `programs-lent-2026-12-24.tsv` | the statements and the programs before a row could be lent and a captured variable read where it lies (`before`) and with both (`now`), and on bytecode |
| `results/seldom-calls-2026-12-24.tsv` | 43 programs and statements before and after a body's seldom calls kept the machine's registers (decision 0014), in millions |
| `results/micro-2026-12-27-before.tsv`, `micro-2026-12-27.tsv`, `micro-as-built-2026-12-27.tsv` | the micro programs before machine code called machine code and with it, every instruction that has machine code as machine code, and as a build makes them |
| `results/compute-2026-12-27-before.tsv`, `compute-2026-12-27-after.tsv`, `awfy-2026-12-27.tsv`, `systems-2026-12-27.tsv` | the 25 compute programs, twelve of Are We Fast Yet in CigScript (cig-script's `bench/field`) and the seventeen of cigar-script's `bench/systems`, before and after, in millions of instructions and cycles |
| `results/micro-every-2026-12-31.tsv` | the statements that a profile tells the plan of, on interface 18, whose machine code compares texts and looks for keys by itself |
| `choices.py` | does the plan choose right? Each loop of a file such as `tests/loops.txt` with the machine code the plan gives it, with all of it and with none, in cycles and instructions a turn |
| `making.txt`, `results/making-2026-12-29.tsv` | loops that make a list or a map of so many values in each turn, and their rows |
| `raising.txt`, `results/raising-2026-12-30.tsv` | loops that raise in each turn, in one of ten or in none, and their rows |
| `results/model-margin-2026-12-23.tsv` | what `--auto` predicts of 20 programs' kept profiles beside the count of a run with the code and without it, with a bucket of samples read at its lower edge and at its middle |
| `results/first-builds-2026-12-30.tsv` | what a script's first build costs and what the next run gains, before and after a function without a sample was counted by its callers' samples: 38 programs, stopped after 600,000 and after 2,560,000 steps; user instructions, bodies and bytes |

## Run it

It needs `perf`, a `cigcompile` and the `cig` it builds on, and one CPU to hold the runs to (a performance core on a processor that has two kinds).

```sh
# the runtime the counts here used: cig as a release is built, from a checkout of cig-script at the
# commit this compiler pins (static, its own allocator; a cig built for glibc counts about a tenth more)
CC_x86_64_unknown_linux_musl=musl-gcc cargo build --release --locked \
    --target x86_64-unknown-linux-musl --bin cig    # target/x86_64-unknown-linux-musl/release/cig
# the compiler, in this repository
cargo build --release --locked --bin cigcompile     # target/release/cigcompile
```

```sh
# the figures: every instruction that has machine code as machine code, whatever the plan says
python3 count.py --cc CIGCOMPILE --runtime CIG --programs micro --sides c,off \
    --build-env CIGCOMPILE_BODIES=every --cpu 2 --runs 7 --out micro-every.tsv
python3 costs.py micro-every.tsv

# a set of programs as a build makes them: stage c against stage b and against itself with native code off
python3 count.py --cc CIGCOMPILE --runtime CIG --programs CIG-SCRIPT/bench/compute \
    --only maps,strings,words --cpu 2 --runs 7 --out three.tsv

# the four small loops, as a build makes them: each must read "1 bodies" and run far under its stage b
python3 count.py --cc CIGCOMPILE --runtime CIG --programs micro \
    --only addany,float,sumidx,countto --sides b,c --cpu 2 --runs 5 --out small.tsv
```

`--sudo` runs `perf` as root and the counted program as you, for a machine where `perf` needs it. Every program runs in a scratch home with `CIG_SEAL_KEY=file` and `CIG_MAX_STEPS=0` (`--steps` sets a budget), once to warm and then `--runs` times; a row is `ok` only when every run exits 0 and prints the program's `.expect` file (or, for a program without one, what its stage `b` program prints). A row carries the sha256 of the built program and how many bytes of machine code it has, so a plan that changed shows.

## How a figure is read from it

Each micro program is `base` with one statement more, so (program - base) / 100,000 is that statement's cost a turn: on the `off` side the interpreter's, on the `c` side machine code's. `arith` adds nine plain instructions (a `steps` and eight operations on proven ints), which gives one plain instruction each way. A statement that also adds PLAIN plain instructions costs, for the rest of what it adds,

    beyond = (machine code - interpreter) + PLAIN * (plain in the interpreter - plain as machine code)

more as machine code than in the interpreter. That is what `quick`, `quick_call`, `stretch` and a failed guess stand for in the plan. The plan's unit is fixed by `interp` = 15: one unit is a fifteenth of a plain interpreter instruction.

## Measured on 2026-12-03

One x86-64 laptop, a performance core, 7 runs; this compiler on cig-script `da5cd6f` (the pin), `cig` built for `x86_64-unknown-linux-musl` as a release is. Another build was running on the machine: read the cycles accordingly.

### Every instruction that has machine code: machine instructions a turn

A turn of the base loop (two `steps`, an add, the loop's own instruction): 127.0 in the interpreter, 29.1 as machine code.

One plain instruction: 41.1 in the interpreter, 7.9 as machine code (`arith` over its nine).

| program | plain added | interpreter | machine code | machine code - interpreter | beyond the interpreter, plain taken out | in plain interpreter instructions | what it adds |
|---|---:|---:|---:|---:|---:|---:|---|
| arith | 9 | 370.1 | 71.5 | -298.5 |  |  |  |
| constant | 1 | 103.0 | 120.1 | +17.1 | +50.2 | 1.2 | loadk of a string: quick, a path of the runtime's own |
| move | 1 | 99.0 | 90.0 | -9.0 | +24.2 | 0.6 | mov of a string: a guess that fails every turn, then quick |
| build | 2 | 782.8 | 838.1 | +55.3 | +121.6 | 3.0 | loadk of a string, interp (quick, second tier), mov of a string (fails, then quick) |
| has | 4 | 1004.1 | 1028.4 | +24.3 | +157.0 | 3.8 | loadk of a string, mov of a map (fails, then quick), callm has (quick, second tier) |
| map-set | 1 | 452.0 | 564.1 | +112.1 | +145.3 | 3.5 | setindex by a string: the index form fails every turn, then quick |
| map-get | 1 | 384.0 | 489.0 | +105.0 | +138.2 | 3.4 | getindex by a string: the index form fails every turn, then quick |
| list-mod | 2 | 85.1 | 14.1 | -71.0 |  |  |  |
| list-get | 2 | 168.1 | 44.3 | -123.8 | -57.4 | -1.4 | getindex of a list by a proven int: inline, the list in view |
| field-get | 1 | 124.0 | 37.1 | -87.0 | -53.8 | -1.3 | getfield: inline, the map's values in view |
| push | 2 | 431.5 | 256.8 | -174.7 | -108.4 | -2.6 | mov of a list (fails, then quick), callm push (the runtime's own function) |
| stretch | 1 | 102.1 | 369.1 | +267.1 | +300.2 | 7.3 | mod of a float: a stretch of one instruction |

### Every instruction that has machine code: cycles a turn

A turn of the base loop (two `steps`, an add, the loop's own instruction): 17.6 in the interpreter, 5.0 as machine code.

One plain instruction: 9.8 in the interpreter, 0.9 as machine code (`arith` over its nine).

| program | plain added | interpreter | machine code | machine code - interpreter | beyond the interpreter, plain taken out | in plain interpreter instructions | what it adds |
|---|---:|---:|---:|---:|---:|---:|---|
| arith | 9 | 87.8 | 8.3 | -79.5 |  |  |  |
| constant | 1 | 14.3 | 20.5 | +6.1 | +15.0 | 1.5 | loadk of a string: quick, a path of the runtime's own |
| move | 1 | 12.8 | 27.9 | +15.1 | +24.0 | 2.5 | mov of a string: a guess that fails every turn, then quick |
| build | 2 | 131.3 | 147.4 | +16.1 | +33.8 | 3.5 | loadk of a string, interp (quick, second tier), mov of a string (fails, then quick) |
| has | 4 | 185.7 | 210.3 | +24.6 | +60.0 | 6.1 | loadk of a string, mov of a map (fails, then quick), callm has (quick, second tier) |
| map-set | 1 | 93.0 | 97.7 | +4.7 | +13.5 | 1.4 | setindex by a string: the index form fails every turn, then quick |
| map-get | 1 | 96.4 | 98.0 | +1.7 | +10.5 | 1.1 | getindex by a string: the index form fails every turn, then quick |
| list-mod | 2 | 10.0 | -0.3 | -10.3 |  |  |  |
| list-get | 2 | 38.9 | 2.1 | -36.8 | -19.1 | -2.0 | getindex of a list by a proven int: inline, the list in view |
| field-get | 1 | 20.7 | 1.8 | -18.9 | -10.0 | -1.0 | getfield: inline, the map's values in view |
| push | 2 | 83.7 | 79.5 | -4.2 | +13.5 | 1.4 | mov of a list (fails, then quick), callm push (the runtime's own function) |
| stretch | 1 | 11.6 | 44.9 | +33.3 | +42.1 | 4.3 | mod of a float: a stretch of one instruction |

## Measured on 2026-12-20

The same laptop, core and kit, 7 runs; this compiler at `64ee74f` on cig-script `86baabd` (the pin), `cig` built for `x86_64-unknown-linux-musl` as a release is, both with rustc 1.99.1. Other builds were running on the machine: the cycles are a second opinion and no more.

**Nothing moved.** A turn of the base loop is 127.0 machine instructions in the interpreter and 29.1 as machine code, one plain instruction 41.1 and 7.9, as on 2026-12-03. One program's rows differ past a tenth of an instruction a turn: `build` takes 16.6 fewer each way, so what is read from it is the same.

| program | interpreter, 2026-12-03 | 2026-12-20 | machine code, 2026-12-03 | 2026-12-20 | beyond the interpreter, plain taken out, 2026-12-03 | 2026-12-20 |
|---|---:|---:|---:|---:|---:|---:|
| arith | 370.1 | 370.1 | 71.5 | 71.2 |  |  |
| constant | 103.0 | 103.0 | 120.1 | 120.0 | +50.2 | +50.2 |
| move | 99.0 | 99.0 | 90.0 | 90.0 | +24.2 | +24.2 |
| build | 782.8 | 766.2 | 838.1 | 821.2 | +121.6 | +121.5 |
| has | 1004.1 | 1004.0 | 1028.4 | 1028.1 | +157.0 | +156.9 |
| map-set | 452.0 | 452.0 | 564.1 | 564.0 | +145.3 | +145.2 |
| map-get | 384.0 | 384.0 | 489.0 | 489.0 | +138.2 | +138.2 |
| list-mod | 85.1 | 85.1 | 14.1 | 14.1 |  |  |
| list-get | 168.1 | 168.1 | 44.3 | 44.1 | -57.4 | -57.5 |
| field-get | 124.0 | 124.0 | 37.1 | 37.0 | -53.8 | -53.8 |
| push | 431.5 | 431.5 | 256.8 | 256.6 | -108.4 | -108.4 |
| stretch | 102.1 | 102.1 | 369.1 | 369.0 | +300.2 | +300.2 |

Machine instructions a turn (`results/micro-every.tsv`, `results/micro-every-2026-12-20.tsv`; `costs.py` prints either file's tables whole, cycles included).

## The figures: in the plan, measured twice, and now

In the plan's units (15 = one plain instruction in the interpreter: 41.1 machine instructions; in cycles 9.8 on 2026-12-03 and 8.7 on 2026-12-20).

| figure | in `COSTS` until 2026-12-20 | by instructions, 2026-12-03 | 2026-12-20 | by cycles, 2026-12-03 | 2026-12-20 | in `COSTS` now | how it was read |
|---|---:|---:|---:|---:|---:|---:|---|
| `native` | 3 | 2.9 | 2.9 | 1.4 | 1.5 | 3 | `arith` over its nine, machine code |
| `interp` | 15 | 15 | 15 | 15 | 15 | 15 | the unit |
| two `steps` in a row, in the interpreter | 30 (two instructions) | 16 | 16.3 | | | 15 in a function with no body, 30 in one that keeps a body | a turn of `base` (127.0) less two plain instructions: the fast loop counts the pair in one |
| `quick` (a kind the runtime has a path for) | 5 | 18 | 18.3 | 23 | 23 | **12** | `constant` |
| `quick_call`: a string built | 20 | 17 | 17.2 | -8 (noise: not a reading) | -15 (the same) | **25** | `build` less `constant` and `move` |
| `quick_call`: a method of a map | 20 | 30 | 30.1 | 32 | 40 | **25** | `has` less `constant` and `move` |
| a `mov` of a string, list or map, beyond the interpreter | 2 (a guess taken to hold 70 in 100) | 9 | 8.8 | 37 | 39 | 2 | `move`: the guess fails every turn, and the runtime runs the instruction |
| an index by a string, beyond the interpreter | -1 to 4 (an index form taken to hold 50 to 60 in 100) | 50 to 53 | 50.4, 53.0 | 16 to 21 | 32, 33 | -1 to 4 | `map-get`, `map-set` |
| `stretch` | 120 | 110 | 109.5 | 65 | 73 | 120 | `stretch` |
| `index_interp`, `index_native` | 30, 10 | 30, 11 | 30.3, 11.0 | 44, 4 | 38, 5.5 | 30, 10 | `list-get` less `list-mod` |
| `field_interp`, `field_native` | 24, 8 | 30, 11 | 30.2, 10.6 | 17, 1 | 23, 5.0 | 24, 8 | `field-get` less one plain instruction |
| `push_native` less `push_interp` | -40 | -48 | -48.4 | -16 | +14 | -40 | `push` less `move` |
| the `nop`s after an index instruction | 15 each in the interpreter, 3 as machine code | 0 | 0 | 0 | 0 | 0 | not counted, read from the source: the interpreter goes on past them (`past_nops` in cig-script's `src/vm/mod.rs`); machine code emits nothing |
| `turns` | 10 | | | | | **20** | not measured: fit (below) |

Not measured here: `enter`, `out`, `begin`, `carry`, `view`, `guess` and `turns`. The loops this was made for are at a top level and entered once a run.

The rows of `results/micro-every.tsv` were counted before `count.py` held a program that has no `.expect` file to what its stage `b` program prints. A second pass with that check in place gave `ok` for all 28 rows and the same least counts to 0.26%. `costs.py` reads the thirteen programs of the base loop and passes over the four small loops.

## What was done with it on 2026-12-03

**One rule changed: the `nop`s after an index instruction are no items of a loop.** Nothing else in the plan moved, and no figure. (What this section says is still weighed, and what it says was left, changed on 2026-12-20: the next section.)

| program | stage c ÷ stage b before | after | stage c ÷ native off before | after |
|---|---:|---:|---:|---:|
| `maps` | 1.036 | 1.015 | 1.035 | 1.014 |
| `words` | 1.013 | 0.970 | 1.012 | 0.968 |

Instructions, least of 7 (`results/compute-before.tsv`, `compute-after.tsv`); the other 19 programs are byte for byte what they were. `words` loses its counting loop's machine code and keeps its push loop's. `maps` loses its insert loop's and keeps the lookup loop's, which still runs a little slower than its bytecode.

**The second `steps` of a pair is still weighed as an instruction of the interpreter's, though the VM runs the pair as one where the function has no body.** Taking it off was tried and taken back. It is true of the VM, and it puts `maps` at 1.000. But a loop's machine code is charged a tenth of an entry and a leave every turn (`turns` = 10, 30 units), far too much for a loop that makes thousands of turns, and the pair counted twice is what has been offsetting it. With the pair counted once and nothing else moved, small loops of inline forms lose their machine code and run as bytecode:

| program | what it is | with machine code (the plan as it is) | as bytecode (stage b) |
|---|---|---:|---:|
| `addany` | one add on a value of unknown type | 146,963,725 | 368,712,832 |
| `float` | one float add | 200,971,412 | 377,721,218 |
| `sumidx` | one list read by an index of unknown type, summed | 215,996,263 | 617,733,520 |
| `countto` | a counting loop to a bound of unknown type | 107,956,280 | 368,713,014 |

Instructions, least of 5. The first three came out as stage `b` programs under the pair rule (`countto` kept its machine code, and is here as the plainest loop of the kind). So the pair, `turns`, `quick` and `quick_call` are one refit, made together and on time, not instructions: these four are its floor, and `maps`, `words`, `strings` and `regex-ish` its other side.

**`quick` and `quick_call` were left at 5 and 20,** though they measure 18 and 17 to 30. With the measured figures alone the plan also gives up two loops that run 5 to 10% fewer instructions as machine code (`strings`, `regex-ish`), for the same reason: the share of entering and leaving.

**Three things here are the runtime's to fix.** A function that has a body runs the loops it leaves on a second copy of the fast loop that does not pair `steps`: one reason `maps` is still at 1.015 is that its insert loop, left beside the lookup loop's body, runs unpaired. A guess that fails is run by `quick` and never counted against its body, so a move of a map before every method call fails every turn of a run. And that move goes through the fast path's whole function, 24 instructions and 24 cycles beyond the interpreter's own.

## What was done with it on 2026-12-20: the pair, `turns`, `quick` and `quick_call`, together

**The pair of `steps` is weighed as the VM runs it.** The VM counts two `steps` in a row in one instruction only in a function without a body; one that keeps a body is read an instruction at a time between its resume points (`Word::paired` and `fast_run_to` in cig-script's `src/vm/mod.rs`). So the plan weighs a function twice at most: first with the second of each pair no instruction where it is left to the VM, and if nothing comes out native the function has no body; if anything does, again with every `steps` an instruction, which is what a loop left beside the body costs.

**`turns` is 20 (it was 10), `quick` 12 (5), `quick_call` 25 (20).** No other figure moved: none measures differently from 2026-12-03.

### What holds each figure where it is

With the pair weighed once, 254 sets of the three were tried on the 21 compute programs and the four small loops (`results/trial-sets-2026-12-20.tsv`: the build of each of the 25 under each set). They were built by this compiler with `COSTS` read from the environment, a change made for the trial and not kept; the compiler as it is builds what the trial built with the set taken. Seven loops decide all of it. With tax = (`enter` + `out`) / `turns` = 300 / `turns`, in whole units:

| loop | as machine code, by the figures | as bytecode | so it is | which it should be, counted |
|---|---|---:|---|---|
| `maps`, the lookup loop (`m.has("k${i * 2}")`) | 47 + `quick` + 2 `quick_call` + tax | 120 | left when `quick` + 2 `quick_call` + tax is 73 or more | left: native, `maps` is 1.016 of its stage `b` program; left, 1.000 |
| `regex-ish`, the loop that pushes a built string | 70 + 2 `quick` + `quick_call` + tax | 140 | native when 2 `quick` + `quick_call` + tax is 69 or less | native: 0.953; left, 1.000 |
| `strings`, the same with one constant | 70 + `quick` + `quick_call` + tax | 140 | native when `quick` + `quick_call` + tax is 69 or less | native: 0.899; left, 1.000 |
| `addany`, `float` | 16 + tax | 45 | native when tax is 28 or less | native: 0.40 and 0.53 |
| `sumidx` | 45 + tax | 75 | native when tax is 29 or less | native: 0.35 |
| `spectral`, the outer loop of `mulav` and `mulatv` | 248 + tax, its inner loop one stretch under the body | 260 | left when tax is 12 or more | left: native, `spectral` is **1.262** of its stage `b` program (681,434,830 instructions against 540,092,658) |
| `maps`, the insert loop, in a function that keeps a body | 42 + `quick` + `quick_call` + tax | 90 | left when `quick` + `quick_call` + tax is 48 or more | left: native beside the lookup loop, `maps` is 1.037 |

Those seven lines say what every one of the 254 sets builds, with no exception. 51 of them leave the lookup loop of `maps` to the VM and change nothing else; all 51 build the same 25 programs.

- **`turns` can be 11 to 25.** At 10 (tax 30) `addany`, `float` and `sumidx` lose their machine code. At 26 (tax 11) `spectral`'s outer loops go native around an inner loop of calls, which machine code can only run as one stretch: the ring weighs a loop held in a stretch as no dearer than the same loop left to the VM, and it runs a quarter more instructions. That is a rule of the plan, not a figure, and it is what bounds `turns` from above. 20 leaves three units before `spectral` flips and thirteen before the small loops do.
- **`quick_call` is one figure for two kinds** that measure 17 (a string built: what `regex-ish` and `strings` make) and 30 (a method of a map: `has`). 25 is between them.
- **`quick` measures 18 and is 12.** `maps`' lookup loop has one `quick`, a string built and a `has`; `regex-ish`'s has two `quick` and a string built. With one `quick_call` for both kinds the two loops are told apart by `quick` + 2 `quick_call` against 2 `quick` + `quick_call`, and with `quick` at 18 they are only when tax is 11 or less, which `spectral` does not allow. At tax 15 and `quick_call` 25, `quick` can be 8 to 14. 12 leaves five units before `regex-ish` loses its loop (5% of the program) and four before `maps` gets its lookup loop back (1.6%).
- Sets nearer the measured `quick` hold everything too, as far as `turns` 25, `quick` 17, `quick_call` 23. They build the same 25 programs, and that one leaves no unit before `spectral` flips and none before `regex-ish` loses its loop.

### The programs

Instructions, least of 7, a stage `c` program over its stage `b` program and over itself with `CIG_NATIVE=0` (`results/compute-2026-12-20-before.tsv`, `compute-2026-12-20-after.tsv`):

| program | before: stage b | stage c | c ÷ b | c ÷ native off | after: stage b | stage c | c ÷ b | c ÷ native off | machine code before | after |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|
| `maps` | 172,889,101 | 175,583,400 | 1.016 | 1.014 | 172,915,407 | 172,922,687 | 1.000 | 1.000 | 6,208 bytes, one body | none |
| `richards` | 55,236,858 | 56,372,726 | 1.021 | 1.015 | 55,237,336 | 56,373,924 | 1.021 | 1.015 | 51,968 bytes | the same program |
| `spectral` | 540,092,590 | 542,967,804 | 1.005 | 1.005 | 540,092,369 | 542,968,142 | 1.005 | 1.005 | 10,120 bytes | the same program |

The other 18 are byte for byte the programs they were, and none is over 1.000 of its stage `b` program. `maps` is the one program whose plan changed: its lookup loop is left, the function has no body, and its insert loop is read paired again. `richards` is not moved by any of the 254 sets.

The four small loops keep their machine code ("1 bodies") and are byte for byte the programs they were (`results/small-2026-12-20.tsv`):

| program | with machine code | as bytecode (stage b) | |
|---|---:|---:|---:|
| `addany` | 146,996,755 | 368,700,738 | 0.399 |
| `float` | 201,002,849 | 377,706,670 | 0.532 |
| `sumidx` | 216,019,873 | 617,721,418 | 0.350 |
| `countto` | 107,995,306 | 368,700,742 | 0.293 |

Beyond the 21: of 168 programs built both ways (cig-script's examples, corpus, scripts, walker tests, `bench/compute`, `bench/micro` and the `cig` fences of its docs; this repository's `tests/**/*.cig`; `micro/`), four build differently. `maps`; cigo's own script, 15 bodies and 109,356 bytes to 14 and 88,527 (`help` 53,386,355 instructions to 53,325,688, `toolchains --markdown` 60,192,446 to 60,132,411, `--version` 2,247,476 to 2,248,715); cigo's test script, 3,824 bytes to none; and `tests/corpus/typed/list-elements.cig`, 34,845 bytes to 38,669 (4,137,599 to 4,147,366, 0.2% more).

### What this leaves

- **A function that mixes such a loop with a native one still pays.** `maps` with `for i in 0..10 { t += i }` added is 1.016 of its stage `b` program before and after (the same program): the function keeps a body, so its lookup loop is native against bytecode read unpaired, and its insert loop is read unpaired. The cure is the runtime's: paired `steps` between the resume points of a function with a body.
- **A loop held in a stretch is weighed as if the VM ran it.** It is what `spectral` at 1.262 shows, and it is why `turns` cannot say what loops here do (they make thousands of turns, entered once). It is also all that stands between `quick` and its measurement: `turns` 100, `quick` 18, `quick_call` 30 builds every one of the 25 programs as the set taken does, `spectral` apart. A held loop's carried calls and its unpaired `steps` are what the ring would have to weigh.
- **`quick_call` is two kinds.** A figure for each (17 and 30) would tell `maps`' loop from `regex-ish`'s without leaning on `quick`.
- `richards` is 1.021 of its stage `b` program and 1.015 of itself with native code off: under the 3% line, and none of these figures moves it.
- **This fit is on instructions.** The section of 2026-12-03 asked for one on time, on a quiet machine, and this machine was not quiet. In cycles a `quick` call costs more than it does in instructions (23 units against 18) where `quick` is now 12, so by time the loops that call the runtime gain less than their counts say: in the cycles of these runs `regex-ish`, `strings` and `words` were 0.96 to 1.00 of their stage `b` programs, and `maps` went from 1.03 to 1.00. A paper run has not been made since.

## Measured on 2026-12-22: a call carried in a stretch

The same laptop and kit, core 5, 7 runs, instructions only (the machine's load average was near 30: the cycles of these rows are not a reading). This compiler with `callf` on a `cig` built from cig-script's tree with `callf` (`x86_64-unknown-linux-musl`, as a release is), rustc 1.99.1. `count.py --programs micro --only base,empty,arith,stretch,move,callf,call-value --sides c,off --build-env CIGCOMPILE_BODIES=every --runs 7 --sudo`, then `costs.py`.

One plain instruction: 41.1 in the interpreter, 7.9 as machine code, as before.

| program | plain added | interpreter | machine code | beyond the interpreter, plain taken out | in units | what it adds |
|---|---:|---:|---:|---:|---:|---|
| stretch | 1 | 102.2 | 368.1 | +299.1 | 109 | mod of a float: a stretch of one instruction |
| callf | 2 | 535.3 | 759.2 | +290.3 | 106 | a `callf`: a stretch of one instruction, the call carried under the body |
| call-value | 2 | 600.4 | 1023.5 | +489.4 | 179 | a function moved into the window (fails, then quick), then `call`: a stretch, the call carried |
| move | 1 | 99.1 | 90.1 | +24.2 | 9 | mov of a string: a guess that fails every turn, then quick |

- **`carry` had never been measured** ("Not measured here", 2026-12-03). For a `call` it is 179 less the move (9) less the stretch (109): 61 units, where the figure is 40 and `stretch` is 120 against a measured 109, so the two together stand at 160 against 170.
- **For a `callf` it is 106 less 109: nothing.** `carry_index` is 0. The plan then weighs a carried `callf` at 120, 14 over what it measures.
- A carried `call` costs 175 machine instructions more than a carried `callf` beyond what the interpreter's own two differ by (65). That is the runtime's, and was not followed here.

`compute-2026-12-22-before.tsv` and `-after.tsv` are the 25 programs at stage `b` and stage `c` on both sides of `callf` (5 runs). No program's plan changed: each has the bodies it had and the same bytes of machine code, `trees` 27 fewer. The geometric mean of stage `c` over stage `b` went from 0.6711 to 0.6771, and none of that is the plan: `fib`'s stage `b` got faster under an unchanged stage `c` (0.0756 to 0.0908), and five programs that hold no `callf` in their machine code run 0.2 to 1.2% more instructions at stage `c` on the new runtime with byte-identical bodies (`richards`, `strings`, `regex-ish`, `nbody`, `words`).

**As a build makes them** (`--sides b,c`, no build environment, 5 runs; the callee `one(n) { snuff n }` has a typed entry of 114 bytes on both sides of `callf`):

| program | before: b | before: c | c/b | with `callf` and `carry_index`: b | c | c/b |
|---|---:|---:|---:|---:|---:|---:|
| `arith-callf` | 112,341,554 | 145,050,799 | 1.291 (no body) | 105,842,024 | 88,667,780 | 0.838 (the loop native around the carried call) |
| `callf` | 75,313,614 | 108,027,994 | 1.434 (no body) | 68,823,835 | 94,125,957 | 1.368 (no body) |
| `call-value` | 75,335,051 | 75,322,184 | 1.000 (nothing compiled) | 75,331,981 | 75,320,010 | 1.000 |

- `arith-callf`'s loop was left to the VM and is machine code around the carried `callf` now.
- **A call the VM makes into a typed entry costs more than the same call interpreted, for a callee of one line,** before `callf` and with it: `callf.cig` has no body on either side, only the entry, and runs 1.43 and 1.37 of its stage `b` program (about 330 and 250 machine instructions a call more). `call-value.cig` calls the same function through a value, where no entry is entered, and is level. Nothing in the plan weighs a typed entry against its bytecode. Not followed here.

## Measured on 2026-12-22: the ways in and out (`view`, `begin`, `out`, `enter`)

The same laptop and kit, 5 runs, instructions only (load average 17 to 41); this compiler with `callf` on a `cig` built from cig-script's tree with `callf`, rustc 1.99.1. These are the figures the section of 2026-12-03 lists as not measured, `carry` apart (it is in the section before this one).

```sh
# the view: every instruction machine code, as the figures of 2026-12-03
python3 count.py --cc CIGCOMPILE --runtime CIG --programs micro --only base,empty,arith,stretch,list-get,list-mod,view \
    --sides c,off --build-env CIGCOMPILE_BODIES=every --runs 5 --out every.tsv
# a body begun at a call: as a build makes it
python3 count.py --cc CIGCOMPILE --runtime CIG --programs micro --only begin,begin-long,line-stretch --sides b,c,off --runs 5 --out built.tsv
python3 costs.py --terms every.tsv built.tsv carried.tsv left.tsv
```

`carried.tsv` and `left.tsv` are `base`, `arith`, `move`, `enter` and `begin` counted with `CIGCOMPILE_BODIES=every` by two trial builds of this compiler, changes made for the measurement and not kept: in both the callee is given no body, so the interpreter runs it on either side; in the second a call is also left to the VM's own loop where a build carries it (`carry` false in `body.rs`, in a body that holds its registers as a build's does: the checked build leaves calls too, and checks every register).

| what | machine instructions | in units | in `COSTS` | how it was read |
|---|---:|---:|---:|---|
| `view` | 31.0 | 11 | 100 | `view` less `stretch` less `list-get`, every instruction machine code |
| `begin` + `out` | 477.6 | 174 | 70 + 50 | `begin` as built, its 40 operations taken out by `begin-long` |
| a stretch in a function's own code | 249.1 | 91 | 120 | `line-stretch` less `begin`, as built |
| a `callf` carried | 254.2 | 93 | 120 + 0 | `enter` and `begin`, the call in a stretch, the callee interpreted: the two agree to a tenth |
| `out` + `enter` | 510.2, 512.2 | 186, 187 | 50 + 250 | `enter` and `begin`, the call left to the VM's loop, the callee interpreted |

- **`out` is not read alone, and no count of whole programs can read it.** A body is left once for every time it is entered, so every program gives a sum: a way in and a way out. The plan uses nothing else: a ring is charged (`enter` + `out`) / `turns`, a line `begin` + `out`.
- **`enter` + `out` is 187 units where the figures hold 300.** The charge a turn is then 9 at `turns` = 20, under the 12 at which `spectral`'s outer loops go native around their inner loop (the section of 2026-12-20). With the measured sum, `turns` from 7 to 15 gives the charge the fit needs (12 to 28), where 11 to 25 does today.
- **Put in as they measure, the figures build worse programs** (`results/trial-measured-terms-2026-12-22.tsv`: `enter` 137, `out` 50, `begin` 124, `view` 11, a trial build of this compiler that reads them from the environment, not kept). At `turns` = 20: `spectral` 1.274 of its stage `b` program (645,296,972 against 506,595,512; three bodies), `maps` 1.037, `words` 1.017 (it is 0.968). At `turns` = 15 or 10 `spectral` and `maps` are the programs they are now, and `words` is still 1.017: its counting loop goes native on `view` alone. With `view` = 11 and nothing else moved, `words` does the same and `trees` gets a second body and runs 1.195 of its stage `b` program (1,645,400,884 against 1,376,749,696). cigo's script goes from 29 bodies to 59 to 66 (not counted). So `view` at 100 has been standing for something else. For `words` the table of 2026-12-03 names a candidate, the index forms by a string that miss every turn (50 to 53 units measured, -1 to 4 in the figures); for `trees` it was not followed. `view` and the index forms' rates are one refit, as the pair, `turns`, `quick` and `quick_call` were. `begin` = 124 alone changes one program of the 36 (cigo's script, 26 bodies for 29).
- **`begin` + `out` is 174 units where the figures hold 120.** It is read from a pull of 40 operations on a parameter with the saving of its seven `steps` and its move taken at a plain instruction's (33.2 machine instructions each): a tenth either way of that assumption moves it 10 units. A pull's body then pays from 15 plain instructions on, where the figures say 11.
- **`view` is 11 units where the figures hold 100.** The interpreter's side adds up (`view` 270.1 a turn, `stretch` and `list-get` 270.2), so what is left on the machine code's side is the view alone.
- **A stretch measures 91 to 93 units in a function's own code and around a carried `callf`,** where the stretch of one instruction in a top-level loop measures 108 (297.2 here, 299.1 in the section before).
- The plan does not choose a way out and in where a stretch can hold the same instructions (120 against 300), so no build of a script without a profile leaves a body at a call: that is why `enter` needs a trial build to be seen.

## Measured on 2026-12-23: the VM as it is now, the ways in fit with `turns`, and a site a profile tells

The same laptop and kit, a performance core, 5 runs, instructions only (other builds were running); this compiler on a `cig` built from cig-script's tree of that night (`x86_64-unknown-linux-musl`, as a release is), both with rustc 1.99.1. `count.py --programs micro --sides c,off --build-env CIGCOMPILE_BODIES=every --runs 5 --sudo`, then `costs.py` (`results/micro-every-2026-12-23.tsv`).

**The interpreter got faster at maps and strings, and no figure the plan uses with no profile moved.** A turn of the base loop is 127.0 machine instructions in the interpreter and 29.0 as machine code, one plain instruction 41.1 and 7.9: a unit is still 2.74.

| program | interpreter, 2026-12-20 | 2026-12-23 | beyond the interpreter, plain taken out, 2026-12-20 | 2026-12-23 | in units |
|---|---:|---:|---:|---:|---:|
| constant | 103.0 | 103.0 | +50.2 | +50.2 | 18 |
| move | 99.0 | 99.1 | +24.2 | +24.2 | 9 |
| build | 766.2 | 766.2 | +121.5 | +123.5 | 45 |
| has | 1004.0 | **611.2** | +156.9 | +157.9 | 58 |
| map-set | 452.0 | **274.1** | +145.2 | +144.2 | 53 |
| map-get | 384.0 | **191.1** | +138.2 | **+151.2** | 55 |
| list-get | 168.1 | 169.1 | -57.5 | -58.5 | |
| field-get | 124.0 | 124.1 | -53.8 | -53.9 | |
| push | 431.5 | 431.5 | -108.4 | -108.5 | |
| stretch | 102.1 | 102.1 | +300.2 | +296.2 | 108 |
| str-eq | | 115.1 | | +343.2 | 125 |
| str-lt | | 105.1 | | +336.2 | 123 |
| str-add | | 368.9 | | +158.3 | 58 |
| list-add | | 1390.9 | | +409.3 | 149 |

A method of a map, and a map read or written by a string, cost the interpreter 39% to 50% less than on 2026-12-20. The plan weighs an instruction the interpreter runs either way at nothing on both sides, so none of that is in a figure it uses with no profile; what machine code pays beyond the interpreter is where it was, but for a map read by a string (55 units for 50).

### A site a profile tells (`COSTS.told`)

An inline form that tests its operands is weighed by an estimate of how often it covers them. Where a profile's record says the operands are ones the form never covers, the site has these figures instead (decision 0010, "a site the plan is told of"). `left` is the statement less its one plain instruction; `native` is `left` and what machine code pays beyond it.

| form | program | as machine code | left to the VM: machine instructions, units | beyond the interpreter: machine instructions, units | `left`, `native` |
|---|---|---|---:|---:|---|
| `==`, `!=` on two strings | `str-eq` | the test fails, then `again` | 74.0, 27 | 343.2, 125 | 27, 152 |
| `<`, `<=` on two strings | `str-lt` | the test fails, then `again` | 64.0, 23 | 336.2, 123 | 23, 146 |
| `+` on two strings | `str-add` | the test fails, then `quick` | 327.8, 120 | 158.3, 58 | 120, 178 |
| `+` on two lists | `list-add` | the test fails, `quick` declines, then `again` | 1,349.8, 493 | 409.3, 149 | 493, 642 |
| a map read by a string | `map-get` | the index form meets no list, then `quick` | 150.0, 55 | 151.2, 55 | 55, 110 |
| a map written by a string | `map-set` | the same | 233.0, 85 | 144.2, 53 | 85, 138 |
| a method of a map | `has` less `constant`, `move` and four plain instructions | `quick`, its second tier | 326.9, 119 | 83.5, 30 | 119, 149 |

A form that goes through `again` costs more than a stretch of one instruction (108): among enough other work the plan holds it in a stretch, and a form `quick` answers stays in the machine code.

Every row of this section is of a loop at a top level with no body around it (`off` is the stage `c` program with `CIG_NATIVE=0`), on the runtime named above. A later runtime counts two `steps` in a row as one in a function that keeps a body too, so a loop left to the VM beside a body costs about 28 machine instructions a turn less there than these rows say of the unpaired loop; the rows were not measured on it.

### `enter`, `turns` and `begin`, together; `view` and the index forms, not

The section before this one measured the ways in and showed that they build worse programs put in one at a time. They were tried together: 192 sets (`enter` + `out` 300 at `turns` 20, or 187 at `turns` 7 to 15; `view` 100, 50, 25, 11; the index forms' estimates as they are, halved, or 0; `begin` 70 or 124) on the 25 compute programs, the four small loops and seven of `micro/` as a build makes them, and 50 of them on cigo's script and its 13 cases (`results/trial-sets-2026-12-23.tsv`, `trial-cigo-2026-12-23.tsv`; a trial build of this compiler that reads the figures from the environment, not kept).

Five of the 36 programs are built differently by any set:

| program | which sets | counted |
|---|---|---|
| `sumidx` | the index estimates at 0; halved, wherever the charge a turn is over 15 | loses its body: 213,987,592 to 618,952,046 |
| `regex-ish` | `turns` 7 and 8 with 187 (a charge of 26, 23) | loses its body: 145,029,405 to 152,430,297 |
| `trees` | `view` 11 with `begin` 70 | a second body: 1,392,026,763 to 1,639,715,754 |
| `words` | `view` 50 or under, unless the index estimates are 0 | 141,176,054 to 148,133,947 |
| `line-stretch` | `enter` 137 | 242,329,730 to 232,428,430, 4.09% fewer |

and with 187 at `turns` 17 `spectral` flips (+26.5%), at 20 `maps` too (+3.6%).

- **`enter` is 137 (it was 250), `turns` 12 (20), `begin` 124 (70).** `enter` + `out` and `begin` + `out` are then the measured 187 and 174, and the charge a turn is the 15 it was (187 / 12), three units from `spectral`'s flip at 11 and five from `regex-ish`'s at 21. Of the 36 programs one is built differently (`line-stretch`, 4.09% fewer instructions). cigo's script gets 28 bodies for 29 and 264,740 bytes of machine code for 280,744; each of its 13 cases is level or up to 0.08% faster, and their sum over stage `b` goes from 9.45% to 8.77%. `turns` 13 and 15 build the same programs.
- **`view` stays 100, and the index forms' estimates stay.** No set that moves `view` survives: at 50 or under `words` is 4.9% slower, at 11 `trees` is 17.8% slower, and cigo gets 33 to 52 bodies with every case slower. The estimates that would stop that (an index of unknown type taken to miss most of the time) take `sumidx`'s machine code, or leave it one unit from that. `view` at 100 has been standing for an index by a string, which the plan cannot tell from an index into a list without a profile. With one it is told (the table above), and `view` can be measured again against programs built from profiles.
- **Two sets do more for cigo and were not taken.** `begin` 150 (25 bodies, 8.22%) is not a measurement. `begin` 124 with the index estimates halved (22 bodies, 7.92%) leaves `sumidx`, which runs 0.35 of its bytecode, one unit from losing its body.

### A typed entry (`entry`, `entry_instr`)

Measured on 2026-12-22 with `micro/callf.cig` and callees of 2 to 49 bytecode instructions: a call from the VM's loop into a typed entry costs 309.5 machine instructions more than the same call interpreted, less 36.8 for each instruction of the callee, level at 8.4 instructions. In units: 113 and 13. The plan gives no typed entry to a function one call of which runs 8 instructions or fewer, that nothing compiled calls and that calls nothing compiled, and no body to a function whose every call goes to its entry (decision 0008, "Typed entries the plan leaves out"). `callf.cig`, 1.368 of its stage `b` program with the entry, has none now.

## Measured on 2026-12-23: volumes from a profile, and what a warm costs

`cig-cherry --auto` sets what the plan says a loop wins a turn against how often a kept profile says the loop turns, and against what a warm costs once (decision 0010, "What pays"; the figures are `FIGURES` in `crates/cig-codegen/src/pays.rs`). Three things were counted for it, on the runtime of cig-script's tree of 2026-12-23 built as a release is, with the profile each case's own three ordinary runs keep (`cig run --engine vm`); user instructions on one performance core, least of 3.

```sh
# the turns a profile gives each loop of a script: a row a loop
cargo run -p cig-codegen --example volumes -- script.cig profile.bytes
```

The profile is the bytes a compiler is handed: a launcher that stands where cig looks for `cig-cherry` and keeps its standard input has them, after the script's text.

### The turns a run (`results/volumes-2026-12-23.tsv`)

| reading | least | median | most | over the exact count | under half of it |
|---|---:|---:|---:|---:|---:|
| the greatest single `steps` of the loop | 0.540 | 0.819 | 8.191 | 10 of 43 | 0 |
| the samples at the `steps` every turn runs, together, over the steps those count | 0.540 | 0.746 | 4.095 | 2 of 43 | 0 |

- **The greatest is over the turns where a loop has many `steps` and few samples at each.** `spectral`'s outer loop in `mulav` turns 2,000 times and reads 16,381; cigo's `hook_line_canonical`, with 28 `steps`, reads 2.51 and 1.34 times its turns; `fannkuch`'s outer loop 1.63; `richards`' scheduler loop 1.64.
- **Read together they are 0.54 to 0.95 of the count in 41 of 43.** The two over are `richards`' loop at 1.17 (10,000 turns, 0.6 samples expected at each `steps`) and `spectral`'s 2,000-turn loop at 4.1 (two samples where half a sample is expected). A loop under a quantum of steps a run is noise whatever is read.
- **12 loops and functions of 1,000 turns or more have no sample.** Six are functions with no `steps` of their own (one-expression pulls called 30,002 to 100,000 times); the others turn 1,247 to 5,456 times. `nbody`'s top-level loop, 20,000 turns, has none either: the top level took fewer than four samples, so the profile holds no record of it.

### What a warm costs once (`results/warm-costs-2026-12-23.tsv`)

| what | counted | the figure | each count over the line |
|---|---|---|---|
| a process that compiles nothing | 2.39 M (`strings`, 35 bytecode instructions) to 31.2 M (`nbody`, 434); cigo, 108,770 instructions, 5,795 M | 1,251,656 + 77,639 a bytecode instruction of the module (20 small scripts) | 0.55 to 1.51; cigo 0.69 |
| a compile | 18 scripts, 1,056 to 263,915 bytes of code | 4,680 a byte of machine code made | 0.79 to 1.10 |
| an answer kept by cig (verified, loaded once, signed, written) | 17 scripts | 1,092,299 + 28.91 a byte of code | 0.85 to 1.32 |

- **A compile goes by the bytes it makes.** By the function's bytecode instructions the same 18 compiles are 31,453 to 1,814,871 instructions each.
- **Trusting the compiler is not in these.** `cig cherry warm` of a script with nothing to warm costs 117,895,768 instructions, 2 M of them the compiler's two starts. The rest is `cig-cherry --versions` (48,947,935: the sha256 of its own file of 19 MB) and cig's own hash of that file, at every look and whatever the answer.

### What `--auto` chooses (`results/auto-choice-2026-12-23.tsv`)

One `cig run`, over the same run on its bytecode. The plan's entry is `cig cherry warm` from the kept profile; `--auto`'s is the same with the compiler started with `--auto`, and where it answers a section with no code, or no profile is kept, nothing is warmed.

| program | the plan's entry | `--auto`'s entry | `--auto` predicted a run | counted a run |
|---|---:|---:|---:|---:|
| `mandel` | 0.1079 | 0.1079 | 454,989,142 | 518,338,152 |
| `fannkuch` | 0.2940 | 0.2940 | 291,791,715 | 391,950,998 |
| `fib` | 0.0840 | 0.0841 | 60,532,745 | 144,355,600 |
| `loop` | 0.2370 | 0.2370 | 50,111,890 | 67,524,251 |
| `sieve` | 0.3610 | 0.3610 | 261,310,302 | 241,912,783 |
| `nbody` | 0.3872 (3 bodies) | 0.3855 (1 body) | 299,720,218 | 701,636,331 |
| `lists` | 0.9277 | 0.9277 | 12,753,837 | 11,693,409 |
| `strings` | 0.8954 | 0.8954 | 6,288,625 | 7,582,026 |
| `regex-ish` | 0.9516 | 0.9516 | 6,287,738 | 7,400,595 |
| `words` | 0.9490 | 0.9490 | 6,101,409 | 7,463,768 |
| `richards` | 0.9867 | 1.0000 (refused) | 23,502,534 | 716,898 |
| `spectral` | 1.0070 | 1.0000 (nothing) | 0 | -3,572,756 |
| `trees` | 1.0102 | 1.0000 (nothing) | 0 | -14,013,173 |
| cigo, `agent hook` with a heredoc | 1.0095 | 1.0000 (refused) | 6,609,565 | -10,217,609 |
| cigo, `agent hook` with 200 commands | 1.0054 | 1.0000 (refused) | 11,159,811 | -18,647,659 |

- **The error of the prediction is 0.57** as the 90th percentile over the 14 programs that save 3% of their run and have a profile (median 0.17): `nbody` 0.573 and `fib` 0.581 are the two over 0.26, and both predict less than is counted. On exact turns it was 0.39 (2026-12-22). It is taken over the programs that save 3% or more: under that the prediction is too high by up to 32 times (`richards`), and what refuses such a program is the cost of the warm.
- **No program is over its bytecode with `--auto`'s entry,** where the plan's is over it for `spectral`, `trees` and eleven of cigo's commands.
- **The rule sets a warm against 16 runs to come.** `strings`, `regex-ish` and `words` each save about 6.2 M a run by prediction against a warm of 21.6 M, 27.3 M and 49.1 M: they pay from 6, 7 and 13 runs and are warmed. At 4 runs all three were refused, and ran 11.7%, 5.1% and 5.4% over their best path. `richards` pays from 18 and is refused, 1.3% over its best; cigo pays from more than 1,200.
- **A typed entry pays the VM's way in only for the calls the VM makes.** A one-line pull called from a pull with a loop (`pull sq(x) { snuff x * x }`, summed 3,000,000 times) runs at 0.0728 of its bytecode with the plan's two entries. Charged the way in at every call, the short entry was predicted to lose 425 M a run and took its caller's entry with it, and `--auto` answered nothing. Weighed with its caller it is kept, with the plan's bytes. `fib`'s prediction went from 20.1 M to 60.7 M of a counted 144.4 M by the same change.
- **The other programs** have no loop the plan compiles (`closures`, `csv`, `dispatch`, `maps`: the plan names nothing, and the report says so) or keep no profile, because no function of theirs takes four samples in a run: `deltablue`, which runs at 0.405 warmed by hand, the `startup` programs, `hello`, `json`, `json-deep`, `strbuild`, and eleven of cigo's thirteen commands.

## Measured on 2026-12-23: on values of 16 bytes, and records in a list

The same laptop, core and kit; this compiler on cig-script `a38ebc3`, whose value is two words (its decision 0010) and whose `for` and forms are cheaper (otmof-ops/cig-script#368).

**The figures stand.** A turn of the base loop is 126.0 machine instructions in the interpreter and 25.0 as machine code (127.0 and 29.0 before), one plain instruction 41.3 and 7.4 (41.1 and 7.9). What moved by more than a tenth of an interpreter's instruction, in what a form costs beyond the interpreter: a string moved (0.6 to 1.1 of a plain instruction), a method of a map (3.8 to 4.5), two lists joined (10.0 to 4.4), and three that the interpreter does for less now, so machine code saves less on them: a list's element (1.4 to 1.1 saved), a map's field (1.3 to 0.6) and a `push` (2.6 to 1.8).

**A record in a list is a case the plan does not have** (`results/micro-rows-2026-12-23.tsv`, cig-compile#150).

| the statement | interpreter, instructions a turn | machine code |
|---|---:|---:|
| `a = i % 4` | 81.1 | 18.0 |
| `a = xs[i % 4]` | 156.1 | 44.2 |
| `a = b.x` | 94.1 | 35.1 |
| `a = rows[i % 4].x` | 246.2 | 259.4 |
| `rows[i % 4].x = t` | 248.2 | 256.4 |
| `a = grid[i % 4][1]` | 255.3 | 262.5 |

The plan weighs both halves as inline reads, 18 units against 54 left to the VM. They are two calls of the runtime. `richards` is little else, and its body, 24 million instructions a run ahead by prediction, is 4.5 million behind by count.

## Measured on 2026-12-23: a value inside a value, read where it lies

The same laptop, core and kit; decision 0013, on cig-script `753d000` (interface 5 of `cig-native`). `before` is this compiler at `83f3270` on the cig it pinned. Machine instructions and cycles a turn beyond the base loop, both compilers in one session (`results/micro-inside-2026-12-23.tsv`).

| the statement | program | before | now | interpreter |
|---|---|---:|---:|---:|
| `a = rows[i % 4].x` | `row-get` | 259 / 41 | 88 / 15 | 248 / 41 |
| `rows[i % 4].x = t` | `row-set` | 256 / 39 | 79 / 10 | 249 / 42 |
| `s = rows[i % 4].n`, a text | `row-text` | 406 / 62 | 155 / 27 | 273 / 53 |
| `a = rows[k].x`, one row in every turn | `row-same` | 260 / 46 | 40 / 6 | 195 / 29 |
| `a = grid[i % 4][1]` | `grid-get` | 264 / 41 | 82 / 12 | 257 / 47 |
| `grid[i % 4][1] = t` | `grid-set` | 259 / 42 | 75 / 12 | 264 / 48 |
| `a = grid[k][i % 2]`, one row in every turn | `grid-row` | 263 / 46 | 46 / 7 | 257 / 48 |
| `s = names[i % 4][1]`, a character of a text | `text-char` | 598 / 86 | 521 / 72 | 380 / 59 |
| `a = xs[i % 4]` | `list-get` | 44 / 5 | 43 / 6 | 158 / 26 |
| `a = b.x` | `field-get` | 35 / 2 | 36 / 6 | 96 / 13 |

- **The plan's figures stand.** It weighs both steps as inline reads, 18 units together, against 54 left to the VM: 36 units saved are 99 instructions, and 96 are counted (`row-get` less `a = i % 4` on each side, 70 against 166). That was wrong by a factor of five while the row went to a register. A row that stays the same saves 1.6 times as much, and the plan does not know that it does.
- **A character of a text in a list** still asks for a view that is not there and then runs as before.

Programs (`results/programs-inside-2026-12-23.tsv`), in cycles over the bytecode's: `richards` 1.09 to 0.37, `nbody` 0.71 to 0.70, `matmul` 1.21 to 0.32, `life` 0.68 to 0.34, `lcs` 0.83 to 0.35, `particles` 1.28 to 0.95. `deltablue`, `fannkuch`, `sieve`, `lists`, `strings` and `csv` are within 1.2% of the instructions they had.

## Measured on 2026-12-24: rows with a name, and what a function captured

The same laptop, core and kit; decision 0013, its amendment, on the cig of otmof-ops/cig-script#375 (interface 6). `before` is the compiler of the section above on the cig it pinned, so the first two statements have cig's own part of the change as well (otmof-ops/cig-script#374). Machine instructions and cycles a turn beyond the base loop; the last four beyond `up-base`, the same loop in a function (`results/micro-lent-2026-12-24.tsv`).

| the statement | program | before | now | interpreter |
|---|---|---:|---:|---:|
| `rows[i % 4].x += 1` | `row-add` | 1,321 / 232 | 136 / 18 | 375 / 61 |
| `grid[i % 4][1] += 1` | `grid-add` | 1,725 / 301 | 133 / 16 | 387 / 63 |
| `r = rows[i % 4]`, `a = r.x + r.y` | `row-twice` | 240 / 35 | 154 / 21 | 382 / 57 |
| `a = rows[i % 4].x` | `row-get` | 88 / 14 | 83 / 10 | 247 / 39 |
| `a = rows[k].x`, one row in every turn | `row-same` | 40 / 6 | 33 / 5 | 194 / 31 |
| `a = grid[k][i % 2]`, one row in every turn | `grid-row` | 46 / 7 | 38 / 5 | 257 / 47 |
| `a = k`, captured | `up-get` | 113 / 13 | 22 / 2 | 68 / 7 |
| `k += 1`, captured | `up-add` | 652 / 86 | 45 / 5 | 174 / 31 |
| `a = rows[i % 4].x`, captured | `up-row` | 247 / 40 | 81 / 10 | 312 / 56 |
| `r = rows[i % 4]`, `a = r.x + r.y`, captured | `up-row-twice` | 428 / 80 | 152 / 22 | 447 / 78 |

- **A row that is looked at in every turn costs one `look`,** 40 to 45 of the instructions above, however often it is read or written after.
- **The rows of the section above got cheaper too,** by 5 to 8 instructions where the row stays the same: what is known of it is read from the machine's frame where it is used, and nothing is merged after each instruction.

Programs (`results/programs-lent-2026-12-24.tsv`), in cycles over the bytecode's: `nbody` 0.70 to 0.59, `richards` 0.37 to 0.34, `fannkuch` 0.33 to 0.30, `matmul` 0.33 to 0.30, `lcs` 0.35 to 0.32, `particles` 1.59 to 0.32. No other program executes more than 0.1% more.

## Measured on 2026-12-26: every figure again, function by function, and a rule for declared types

cig-compile#171. The figures were last measured before the generator learned to push without copies, to read fields of several shapes,
to write a call in place, to compare a type as a tag and to take declared types as guesses. Three typed programs of cigar-script's
`bench/systems` got next to no machine code (ray-tracer, tail, reverse-complement), and the question was whether the figures keep them
out. cig at 063b51f, cigcompile at afb8592 and this change; one x86-64 laptop, loaded, so instructions (`perf stat`, user, pinned to one
performance core, least of the runs) and cycles as a second opinion.

### The figures (`results/micro-2026-12-26.tsv`, `count.py` with `CIGCOMPILE_BODIES=every`; 62 micro programs, 16 of them new)

A unit is 2.756 machine instructions (a plain interpreter instruction is 41.34, as on every date since 2026-12-03).
A turn of the base loop: 126.0 in the interpreter (126.0 on 2026-12-23), 15.9 as machine code (25.0).

| figure | in COSTS | measured 2026-12-23 (12-20, 12-22 or 12-25 where that is the last) | 2026-12-26 | read from |
|---|---:|---:|---:|---|
| native | 3 | 2.7 (7.4 instructions) | **1.5** (4.12) | arith over its nine |
| interp | 15 | 15 | 15 | the unit |
| two steps in a row, interpreter | 15 / 30 | 16.3 | 15.7 | base less two plain |
| quick | 12 | 18.3 | 17.9 | constant |
| quick_call, a string built | 25 | 17.2 | 26.9 | build (its loop is now a steps and one interp.l: no loadk, no mov) |
| quick_call, a method of a map | 25 | 30.1 | 39.7 | has less constant and move |
| a mov of a string, beyond the interpreter | 2 | 8.8 (16 on values of 16 bytes) | 14.9 | move |
| an index by a string, beyond: read, write | -1 to 4 | 55, 53 | 43.3, **4.1** | map-get, map-set |
| stretch | 120 | 108 | 105.7 | stretch |
| index_interp, index_native | 30, 10 | 30.3, 11.0 | 27.6, 7.3 | list-get less list-mod |
| field_interp, field_native | 24, 8 | 19, 10 (values of 16 bytes) | 18.0, 6.9 | field-get less its steps |
| push_interp, push_native | 80, 40 (native less interp: -40) | -48.4 | 94.1, 37.8 (**-56.3**) | push less its steps and movs; the copies are left out as machine code |
| view | 100 | 11 | 17.4 | view less stretch less list-get |
| call (callf and ret, interpreter) | 150 | 149 (2026-12-25) | 162 | call-small less mul less two mov |
| a callf carried (stretch + carry_index) | 120 + 0 | 93 | 82.3 | callf-stays (NEW: `callf.cig`'s callee is written in place now, so it no longer measures this) |
| a call through a value (stretch + carry), less the move | 120 + 40 | 170 | 214 | call-value less move |
| entry, entry_instr | 113, 13 | 113, 13 (2026-12-22) | a call into an entry: +248 instructions (callee of one line), +190 (`sq`), -548 (20 operations): the line 310 - 37 an instruction still holds | micro-entries.tsv |
| beside | 130 | 132 (363 instructions) | 383 instructions a call = 139 | beside as built (the body the call never begins in) against its stage b |
| told StrEq: left, native | 27, 152 | 27, 152 | 19.1, 170 | str-eq |
| told StrOrd | 23, 146 | 23, 146 | 22.4, 168 | str-lt |
| told StrAdd | 120, 178 | 120, 178 | **80, 136** | str-add |
| told ListAdd | 493, 642 | 493, 642 | **242, 310** | list-add |
| told KeyGet | 55, 110 | 55, 110 | 41.6, 85 | map-get |
| told KeySet | 85, 138 | 85, 138 | **67, 71** | map-set |
| told MapMethod | 119, 149 | 119, 149 | 92, 132 | has less constant, move and plain |
| begin + out, enter + out | 124 + 50, 137 + 50 | 174, 187 | not read again: both need the README's two trial builds (a call left to the VM's loop where a build carries it), and `enter.cig`'s callee is written in place now | |
| guard, leave, held | 1, 280, 9,860 | (2026-12-20, from warmed profiles) | not read again here: they are of a profile's guesses | |
| turns | 12 | fit | not fit again | |

New statements (machine instructions a turn beyond the base loop: interpreter, machine code):
| statement | program | interpreter | machine code | what it says |
|---|---|---:|---:|---|
| `a = sq(i)`, a small pull on numbers | call-small | 598.3 | 18.4 | written in place: 10 instructions over `a = i * i` itself (69.0, 8.0) |
| `one(i)` | callf | 501.3 | 12.3 | the same: it was a stretch of 759 on 2026-12-22 |
| `a = at(xs, i % 4)`, a pull that reads a list | call-list | 712.4 | 55.4 | written in place: 23 over `a = xs[i % 4]` (159.1, 32.1) |
| `f = part(f)`, the pull is `x % 3.25` | call-leaves | 628.4 | **843.4** | a call in place whose function holds an instruction of the interpreter's: 490 over the stretch itself (99.1, 353.1), 215 over the whole call interpreted |
| `w(xs, i)`, the pull has a loop of one turn | callf-stays | 1,144.6 | 1,259.7 | a callf that stays a call, carried: 82 units beyond the interpreter |
| `if type_of(i) == "int" { a = i }` | type-check | 485.9 | **9.1** | callb.l and nej in the bytecode, one compare of a tag as machine code |
| the same on a text (does not hold) | type-check-other | 393.0 | 7.2 | |
| `xs.push(i)`, `ys.push(u)` | push, push-text | 383.4, 409.5 | 108.4, 118.5 | (256.6 on 2026-12-20) |
| `a = rows[i % 4].x`, two shapes | shape-get | 278.9 | 85.5 | 8 over one shape (row-get 246.3, 77.4) |
| `a = xs[i % 4]`, `List<Int>` declared | typed-list-get | 159.1 | 32.1 | the same as list-get with every instruction machine code |
| `a = b.x`, a declared record | typed-field-get | 91.1 | 23.1 | the same as field-get |
| `a = rows[i % 4].x`, `List<P>` | typed-row-get | 246.1 | 77.1 | the same as row-get |
| `s = w[i % 4]`, a character of a text | char-get | 317.9 | **444.0** | no inline form covers a text: 126 worse as machine code; the plan weighs a getindex as an index form (10 against 30) |
| `s = rows[i % 4][1]`, a text in a list | text-char | 415.2 | 563.4 | the same |

As a build makes them (`results/micro-as-built-2026-12-26.tsv`), stage c over stage b in instructions: nine micro programs are slower built than as bytecode:
beside 1.403 (a body beside a call that never begins in it: +383 a call), call-leaves 1.133, str-eq 1.104, str-lt 1.085, callf-stays 1.068
(a loop of one turn entered at every call), text-char 1.043, list-add 1.035, char-get 1.022, empty 1.010 (25,000 instructions in 2.5 M).
`view` and `stretch` get no machine code (1.000), `call-value` none. Everything else is 0.06 to 0.91.

In short: **the interpreter's side has not moved; machine code got cheaper.** A plain instruction is half of what `native`
says (1.5 for 3), an index, a field and a push are under their figures, a map written by a string is level with the interpreter where it
was 53 units over, and three forms have no statement in the table at all: a call in place (10 to 23 instructions over the statement
itself, against a call of 600), a check of a type (9 against 486), and a call in place that leaves (worse than the call).
Where machine code is dearer than its figure: a mov of a text (15 for 2), a method of a map (40 for 25), a character of a text (no figure).

### Function by function (`results/functions-2026-12-26.tsv`, `results/functions-cigo-2026-12-26.tsv`)

47 programs (the 25 of cig's `bench/compute`, its six typed ports, the sixteen of cigar-script's `bench/systems`) and cigo's thirteen
cases, each built as bytecode, as the plan makes it and with a body for every function; then once a function with the plan's choice
for that function turned round (a trial build: a switch leaves one function's body out or adds the one `every` gives; the switch is not
kept). Every row is held to the bytecode's output. Of 230 functions tried in the 47 programs, 10 are wrong by 1% of their program or more; of cigo's 96 bodies, one.

- **Compute set and typed ports: the plan is right.** A body for every function is level or worse on all but `trees` (0.928) and `json`
  (0.984): closures 1.142, dispatch 1.354, json-deep 1.119, lists 1.123, strbuild 1.296.
- **Left, and a body wins:** ray-tracer `hit` 0.718, `trace` 0.912, `unit` 0.972; reverse-complement `flush_sequence` 0.844; a loop of
  tail's top level (0.821 with every body); `trees` `check` 0.926; `json`'s top level 0.984.
- **A body given, and it loses:** bench/systems' json `skip_space` 0.982, `parse_text` 0.986, `parse_value` 0.990 with the body left
  out (loops that turn once or twice a call, in functions called for every value); `trees`' top level 0.983; cigo's
  `hook_line_canonical` 0.981 in its two long hook cases.
- **cigo is over its bytecode in all thirteen cases** (1.012 to 1.053 in instructions), and most of it is not the code: **a byte of
  machine code costs 3.0 to 3.4 instructions at every start.** The plan's 544,064 bytes cost 1,748,107 in `--version`, a body for
  every function's 10,181,824 bytes 30,718,531; hello with every body: 316,640 bytes, 1,013,963. The runtime reads the section and takes
  its SHA-256 before it maps it (`read_image`, cig-script's `src/native.rs`). The plan weighs no bytes.

### What keeps the three programs out

The plan weighs these functions with the generator's own classes (a declared field is `Field(85)`, a call in place `Placed` at 213 to
242 against 354 to 384 left): it is not short of knowledge.

- **ray-tracer: a rule.** With no run seen, `of_a_line` turned every call in a function's straight code back into a carried call
  (decision 0018), and decision 0022 made a declared profile count as no run. `hit` is straight code with three calls.
- **tail and reverse-complement: the figure `view`.** Their loops read a list and then call something that ends the view (a text's
  `len`, a map's `get`, a `push`), so a view is paid every turn: at 100 the loops lose, at the 17.4 a view measures they are planned
  at 90 against 180 and at 199 against 275.
- `trees`' `check` needs both.

### The rule that is in (`Stands::told`, decision 0022 section 4)

Under a declared profile, a function the profile has a record in keeps its line's calls in place. Tried over the 47 programs
(`results/trial-sets-2026-12-26.tsv`, set `T`): ray-tracer **0.659** of the plan before it in instructions and 0.777 in cycles (0.666 of
its bytecode, where it was 1.011), `hit` and `trace` with bodies, 89,760 bytes more; json of bench/systems 1,824 bytes more and level;
every other program the same bytes. cigo and the compute set have no declared profile and cannot change.

### The figures that are not changed, and why (`results/trial-sets-2026-12-26.tsv`)

| set | wins (÷ the plan) | over the bar of 1% |
|---|---|---|
| `V`: view 17 | tail 0.821, reverse-complement 0.844 | regex-redux **1.168**, words **1.031**, hello (systems) 1.014, json (systems) 1.013 |
| `M1`: `V` and stretch 106, index 28/7, field 18/7, push 94/38, quick 18, quick_call 27, call 162, beside 139 | the same; json (compute) 0.979, closures 0.945 | regex-redux 1.300, words 1.031, hello 1.015, json 1.013 |
| `M2`: `M1` and native 2 | as `M1` | as `M1` |
| `VT`, `M2T`: with the rule | ray-tracer 0.641, 0.617 | regex-redux 1.125, json 1.044, words 1.031; `M2T` binary-trees 1.163 |

`view` at 100 is wrong as a cost and right as a guard. It stands in for three things the plan does not weigh:

- **How few turns a loop makes a call.** regex-redux's 1.168 is one body: `match_here`'s `while end < len and takes(atom, text[end])`,
  planned at 215 against 408 once a view is 17; with that one body left out the program is the plan's again. `turns` spreads entering
  and leaving over 12 turns; this loop makes a few, in a function called for every place of the text. The three losing bodies of json
  are the same shape.
- **A read of a map where a list was guessed.** words counts with `counts[w]`, classed `Index(60)` with no record; as machine code that
  read is 85 against 42 left. Charging the miss what it costs over a list's read (64 for 48) does not move the loop.
- **Bytes.** hello's 1.014 is 13,408 bytes of loops in three `_cg_` helpers it never runs: 39 K instructions at a start of 2.8 M.

So no figure moves on this date. What would let `view` move: a loop's turns from something better than one number, a told form or a
proven type for a map's read, and a weight for a body's bytes at a start.

## Measured on 2026-12-27: machine code that calls machine code

Decisions 0026 and 0027. Both sides are built as a release is: static, optimized across crates. "Before" is cigcompile at 53c5ebd on cig 69b251c; "now" is this change on cig-script#415. Instructions, least of five, pinned to one performance core. A unit is 2.63 machine instructions (a plain interpreter instruction is 39.5).

### What changed (`results/micro-2026-12-27-before.tsv`, `results/micro-2026-12-27.tsv`)

Machine instructions a turn beyond the base loop, with every instruction that has machine code as machine code:

| statement | program | bytecode | before | now |
|---|---|---:|---:|---:|
| `f(xs, i)`, a call through a value | call-value | 549 | 1,038 | **134** |
| a call that stays a call | callf-stays | 1,134 | 1,188 | **245** |
| a call of a function with a loop it never comes to | beside | 793 | 1,132 | **192** |
| a call of a function of 82 instructions, and of 162 | begin, begin-long | 2,434, 4,209 | 1,659, 2,255 | 741, 1,337 |
| `if s == "k"` | str-eq | 106 | 487 | **34** |
| `s = "k"` | constant | 90 | 102 | **24** |
| `m.has("k")` | has | 517 | 500 | 424 |
| a sum that begins as an int and goes on as a float | float | 3,449 | 1,273 | 853 |
| an instruction of the interpreter's | stretch | 98 | 358 | 387 |
| `if s < u` | str-lt | 104 | 471 | 487 |
| a call in place whose function has an instruction of the interpreter's | call-leaves | 624 | 846 | 973 |

A question to the runtime costs 6 to 16 instructions more than it did: its host first looks at which record it stands.

### The figures

| figure | in COSTS | measured | read from |
|---|---:|---:|---|
| native | 3 | 1.6 | arith over its nine |
| stretch | 134 | 123 | stretch less its plain instruction |
| view | 7 | 6.5 | view less stretch less list-get |
| index_native, index_interp | 8, 31 | 7.6, 27 | list-get less list-mod |
| field_native, field_interp | 8, 23 | 7.2, 18 | field-get less its `steps` |
| push_native, push_interp | 10, 164 | 11, 117 | push less its `steps` and a `mov` |
| quick_call | 36 | 43, 18 | build; has less what it loads and moves |
| call | 192 | 166 | call-small less mul less a `mov` |
| told StrEq: left, native | 32, 8 | 25, 11 | str-eq |
| told StrOrd | 28, 202 | 25, 184 | str-lt |
| told StrAdd | 139, 199 | 86, 143 | str-add |
| told ListAdd | 390, 458 | 258, 329 | list-add |
| told KeyGet | 52, 105 | 44, 90 | map-get |
| told KeySet | 78, 91 | 73, 76 | map-set |

**What the runtime does is over its figure by 10 to 40%.** The figures were read from a build that wasn't optimized across crates, where it's that much dearer. The plans were then judged by the programs on the build that ships (`results/awfy-2026-12-27.tsv`, `systems-2026-12-27.tsv`, `compute-2026-12-27-after.tsv`), and stand. The figures are read again when the VM's way into machine code changes, which is the next step for `havlak`.

### As a build makes them (`results/micro-as-built-2026-12-27.tsv`)

Four of the 62 are more than 2% slower built than as bytecode, where nine were on 2026-12-26: `call-leaves` 1.32, `str-lt` 1.11, `list-add` 1.04 and `char-get` 1.04 in instructions. All of them hold something with no machine code of its own: a float's remainder, the order of two texts, two lists added, a character of a text.

## Measured on 2026-12-27, in the evening: methods, lengths, numbers, and a plan that follows functions

Decisions 0028 and 0029. Both sides are built as a release is: static, optimized across crates. "Before" is cigcompile at 116308c, which has the afternoon's figures; "now" is this change on cig-script#417. Instructions, least of three, pinned to one performance core, with nothing else running. A unit is 2.63 machine instructions, as it was.

### What is new (`results/micro-2026-12-27-evening.tsv`)

Machine instructions a turn beyond the base loop, with every instruction that has machine code as machine code:

| statement | program | bytecode | now |
|---|---|---:|---:|
| `xs.len()` of a list | length | 252 | **17** |
| `s.len()` of a text | length-text | 248 | **20** |
| `float(i)` | float-of | 229 | **7** |

### The figures

Measured on the build that ships, all of them, which the afternoon's weren't.

| figure | was | now | measured | read from |
|---|---:|---:|---:|---|
| native | 3 | 2 | 1.6 | arith over its nine |
| stretch | 134 | 123 | 122.5 | stretch less its plain instruction |
| index_interp | 31 | 27 | 27.4 | list-get less list-mod |
| field_native, field_interp | 8, 23 | 7, 18 | 7.2, 18.1 | field-get less its `steps` |
| push_native, push_interp | 10, 164 | 11, 117 | 11.1, 116.5 | push less its `steps` and a `mov` |
| answer_native, answer_interp | | 5, 81 | 6.5 and 2.7, 80.8 and 72.1 | length, float-of |
| quick_call | 36 | 30 | 42.5, 18.4 | build, has |
| call | 192 | 175 | 174.6 | call-small less mul less a `mov` |
| told StrEq: left, native | 32, 8 | 25, 11 | 25.3, 11.4 | str-eq |
| told StrOrd | 28, 202 | 25, 184 | 24.6, 183.6 | str-lt |
| told StrAdd | 139, 199 | 86, 143 | 85.7, 143.2 | str-add |
| told ListAdd | 390, 458 | 258, 329 | 258.5, 329.0 | list-add |
| told KeyGet | 52, 105 | 44, 90 | 44.3, 89.7 | map-get |
| told KeySet | 78, 91 | 73, 76 | 72.9, 76.4 | map-set |

**The ways in and out** are from a loop that calls one function, built with a body for the loop, for the function, for both and for neither. That took a compiler with a switch for it, which isn't in this repository. Where the frame is the function's registers alone, the VM goes into its body for 25 more than its own call costs (`inside`, 310 before cig-script#417). A body left at an instruction and entered again after it costs 523 (`out` 166, `enter` 357; 315 was believed). A call that machine code makes of a function on the bytecode costs 150 more than the VM's own (`tried`, 125).

### The programs

`awfy-2026-12-27-evening.tsv`, `systems-2026-12-27-evening.tsv`, `compute-2026-12-27-evening-before.tsv` and `compute-2026-12-27-evening.tsv`: 0.86, 0.82 and 0.94 of the cycles (geometric means over 12, 17 and 25 programs).

As a build makes them (`micro-as-built-2026-12-27-evening.tsv`), the same four of the 65 are more than 2% slower built than as bytecode: `call-leaves` 1.28, `str-lt` 1.11, `list-add` 1.04 and `char-get` 1.04 in instructions.

## Measured on 2026-12-29: what a body makes by itself

A body makes lists and maps by itself since decision 0036, and makes the list of `[x].repeat(n)` longer where it lies. The plan still had each at the price of a call of the runtime, with the same work under it either way. So a loop that does little else than make a list stayed bytecode, though machine code takes half of its cycles.

`making.txt` has a bare loop (`s += i`), and the same with a list or a map of so many values made in each turn: `gone` at the end of the turn, or `kept` until the next one has its own. `choices.py` builds each program as anybody builds it (`plan`) and with a body for every function (`every`), and starts the first once more on its bytecode (`none`). What a program takes to start is taken off. Machine instructions a turn beyond the bare loop's, and the cycles of the whole turn over those on bytecode (`results/making-2026-12-29.tsv`; `kept` costs what `gone` does):

| made in each turn | machine code | bytecode | cycles |
|---|---:|---:|---:|
| a list of nothing | 223 | 252 | 0.64 |
| a map of nothing | 247 | 281 | 0.62 |
| a list of one value | 302 | 427 | 0.61 |
| a map of one value | 332 | 446 | 0.60 |
| a list of two | 320 | 465 | 0.53 |
| a map of two | 351 | 490 | 0.59 |
| a list of eight | 430 | 689 | 0.55 |
| a map of eight | 461 | 757 | 0.57 |
| a list of 32 | 872 | 1,587 | 0.56 |
| a map of 32 | 905 | 1,825 | 0.52 |
| `[null].repeat(8)` | 634 | 1,480 | 0.33 |

In the plan's unit of 2.6 instructions that is `made`: 90 for one with nothing in it, and 115 and 7 for each value for any other. Left to the interpreter it is 102, and 152 and 16. `repeated` is what `repeat` takes beside the literal in front of it: 128, and 405.

**Does the plan choose right?** `choices.py` asks it of every program that `tests/loops.txt` makes, each of which does one thing to one kind of value.

Of 274 programs, each with 100,000 turns, on one fast core (`results/choices-2026-12-30.tsv`, 30 December, as it ships; the three ways print the same every time):

| | cycles, over the plan's choice |
|---|---:|
| no machine code | 4.22 |
| a body for every function | 0.966 |
| the best of the three for each program | 0.925 |

- **Bytecode would be better for four of them:** a field that's missing, asked for with `?.` (0.81), a text built with `"${…}"` (0.83), and two texts or two lists added (0.92, 0.93). Each turn is one request of the interpreter there, and machine code has nothing to do beside it.
- **A body for the whole function would be better for 112,** by one to four cycles a turn. The function that has the loop is called once, so the plan gives it its loops alone, which the VM enters. Such a loop does the same work in some two more instructions a turn, and where the instructions are as many it still takes 6% more cycles. The plan weighs both as equal. In a loop of 6 cycles that's a sixth, in one of 100 nothing.

**The order of two texts** (30 December). `a < b` was the interpreter's to say, through a door that writes the frame home. It's one question to the runtime since decision 0027's last change, and none where one side has a single byte. Instructions a turn, beside the same loop with two ints:

| | machine code | bytecode |
|---|---:|---:|
| `c < "t"` | +10 | +59 |
| `a < b`, the first characters differ | +81 | +10 |
| five characters, the third differs | +100 | +80 |
| 47 characters, the last differs | +417 | +346 |

So asking from machine code costs what the bytecode pays, and is no reason to leave a loop there. In the plan's unit that's 35 for `StrOrd`, where it was 184. (Nearly all of the 417 is the C library's `memcmp`, a byte at a time in the build that ships.)

Beside a single byte any text is as quick as a character, since its first byte settles it: `a < "t"` takes +3 as machine code and +57 on the bytecode. That is `StrByte`: 4, and 37 left to the VM.

**What only an error leads to is weighed by itself.** A handler was a part of the loop around it, as if each turn ran it. Once a list was cheap to make, a loop that raises in every turn and makes a list in its handler got machine code for the handler alone, and took 1.32 of the instructions: the VM unwinds to a handler, so machine code there begins with a way into the body, and it ended with one out of it. Now a handler that leads back to the interpreter's code pays for both ways. One that leads into machine code pays for neither, since the body is entered behind it in any case. And one that lies between the two halves of a stretch belongs to the stretch: cut out, it cost each turn one more run of the interpreter, and `checked-records` took 1.09 of the instructions.

## Measured on 2026-12-30: turns that raise

A `try` weighs nothing since cig-script's decision 0038, so a loop with one in it is planned as the loop without. What is raised in it is no part of the plan: an error ends the machine code that it's raised in, and the VM enters the body again at the catch. `raising.txt` has loops that raise in each turn, in one of ten or in none, and `choices.py` runs them. Machine instructions a turn (`results/raising-2026-12-30.tsv`):

| the loop | as planned | all machine code | bytecode | cycles, planned to bytecode |
|---|---:|---:|---:|---:|
| nothing raised | 44 | 52 | 216 | 0.39 |
| raised in the loop | 1,362 | 1,758 | 1,111 | 1.21 |
| raised in one turn of ten | 223 | 230 | 354 | 0.74 |
| coughed in the loop | 1,234 | 1,827 | 1,234 | 1.03 |
| coughed behind a test | 1,550 | 1,864 | 1,287 | 1.22 |
| raised by the runtime | 2,017 | 2,014 | 1,800 | 1.12 |
| raised by who is called | 2,032 | 2,390 | 1,612 | 1.28 |
| raised by who is called, in one turn of ten | 282 | 297 | 850 | 0.41 |
| coughed by who is called | 1,681 | 2,406 | 1,681 | 1.01 |
| caught by who is called | 2,284 | 3,029 | 1,728 | 1.36 |
| a loop in a catch | 2,747 | 2,162 | 3,756 | 0.69 |

**What an error costs a body that it leaves.** The error itself, made, caught and let go of, takes some 900 instructions either way. With a body for every function, which is never given up, one that's raised in the loop takes some 650 more than on bytecode: the way out, and the way in again at the catch. One that comes out of a function that the loop calls takes some 780 more.

**What the plan can know of it.** A `cough` ends the way that it stands on and weighs nothing. So does a call of a function that only coughs, which has no `ret`. Where each turn of a loop ends so, only an error leads round it, and the loop is left to the interpreter. As long as the plan didn't look for that, the benchmark `raised-thrown`, whose function coughs in every turn, took 1.19 of the instructions of the build before. With it, it took 0.88.

**What only a run can know.** An index past the end, a division by zero or a `cough` behind a test looks like any other. The runtime counts an error that ended a body, and that the same function catches, as a guess that failed. It closes the way into the body after 64 of them in under 1,024 steps (cig-script's decision 0008). From there the loop runs as bytecode in a VM that has bodies, which takes 1.12 to 1.32 of the instructions it takes in one without: each error leaves the VM's loops for the driver that looks for a body, and comes back. An error that came out of a function that the body had called wasn't counted at first, and such a loop stayed at 1.65 of its bytecode. Nor was one of the body's own for the hours in which the walk made functions with a `try` and took an error for something that happens once.

**A loop in a catch has a ring as any other does.** For a day it had none: what only an error leads to was dropped from every ring, and in a catch that's all there is. Such a loop took 164 instructions a turn where its machine code takes 66.

## Measured on 2026-12-23: how far a prediction is over the count

`cig-cherry --auto` believes a saving that is more than `1 + E` times its cost. `E` was 0.57, the 90th percentile of the prediction's error either way. With the access forms `richards` saves 32.5 million instructions a run of 43.9, is predicted at 23.8, and was refused: 16 runs at 23.5 million are 376 million, against 1.57 times the 258 million of its compile.

| program | predicted | counted | predicted over counted |
|---|---:|---:|---:|
| `sieve` | 261.3 M | 198.2 M | 1.32 |
| `lists` | 12.8 M | 10.8 M | 1.19 |
| `words` | 6.2 M | 5.5 M | 1.13 |
| `regex-ish` | 8.6 M | 8.1 M | 1.07 |
| `strings` | 6.4 M | 6.1 M | 1.06 |
| `countto`, `mandel`, `addany`, `float` | 275.7 to 455.0 M | 288.2 to 477.4 M | 0.92 to 0.96 |
| `sumidx`, `fannkuch` | 356.2 M, 291.8 M | 414.2 M, 343.8 M | 0.86, 0.85 |
| `richards`, `loop` | 23.5 M, 50.1 M | 32.5 M, 70.3 M | 0.72, 0.71 |
| `nbody` | 296.5 M | 543.4 M | 0.55 |
| `fib` | 60.5 M | 141.4 M | 0.43 |

- **The margin was set by the two programs that save twice what is predicted.** It is there for savings that do not come. Of 15 programs that save 3% of their run nine in ten are predicted at 1.187 times the count or less: `E` is 0.19.
- **What that changes:** `richards` pays from 14 runs, where it was 18, and is compiled. Nothing else in the set moves. cigo's two hook commands, which are predicted to save 7 and 11 million and lose 10 and 19 (11% of their run, with the access forms too), pay from 1,010 and 617 runs and stay refused by what their compile costs.
- **A bucket read at its middle was tried and not taken.** A bucket holds a power of two of samples, and its lower edge is 0.70 of the exact count at the median over 28 loops; its middle, `(3 x 2^k - 1) / 2`, is 0.95, with 0.24 for the error's 90th percentile where the edge has 0.36. But the saving a turn is as much too high as the edge is too low: read at the middle, the predictions go from 0.88 of the count to 1.23 (geometric mean) and the 90th percentile of their error from 0.45 to 0.59. `richards` does not move at all: its loops take one sample each. Both have to be set right together.

## Measured on 2026-12-31: what a profile tells of a site

`told` in the plan says what an instruction costs whose operands a profile names and no inline form covers: left to the VM, and as machine code. Its figures were those of 27 December. Since then machine code puts two texts in order by itself, and for a key it asks the runtime once where the value lies (cig-script's interface 18). So a loop that sets a key had a figure of 76 against 73 and was left to the bytecode, where a program built without a profile has it as machine code. `maps` of `bench/compute` ran 56% of its steps in machine code under `cig run`, whatever its runs had recorded, and a compiled program took 0.88 of the time on GitHub's x86-64 machine.

The same kit, on the runtime and the compiler as they ship at interface 18, 5 runs, one performance core. A unit is a fifteenth of a plain instruction in the interpreter, which takes 37.6 machine instructions; as machine code it takes 2.7.

| figure | left, native before | machine instructions a turn, both ways | left, native now | from |
|---|---:|---:|---:|---|
| told StrEq | 25, 11 | 119.0, 8.0 | 32, 2 | str-eq |
| told StrOrd | 25, 35 | 102.1, 7.1 | 26, 2 | str-lt |
| told StrAdd | 86, 143 | 332.1, 556.1 | 117, 221 | str-add |
| told ListAdd | 258, 329 | 615.8, 854.9 | 231, 340 | list-add |
| told KeyGet | 44, 90 | 175.0, 131.1 | 55, 51 | map-get |
| told KeySet | 73, 76 | 393.1, 135.1 | 142, 53 | map-set |
| told MapMethod | 129, 143 | 516.1, 235.1 | 110, 90 | has, less constant and move |

`StrByte` and `StrGrow` stay: they were measured with the code that they have now.

**What it changes.** Of 48 programs (21 of `bench/compute`, twelve of Are We Fast Yet, ten everyday ones and the five of cig-script's first runs) 46 get the same machine code for the same question, byte for byte. `maps` has its first loop as machine code as well, and runs all of its steps there. `page` takes 0.98 of the cycles.

**And one figure for cig:** the interpreter takes 393 instructions to set a key that a small map has, where it took 231 on 27 December. That's the interpreter's own loss, and not the plan's.
