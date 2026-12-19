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
| `results/trial-programs-2026-12-20.tsv` | the counts of the programs those sets build that no build makes now (`spectral` with three bodies, `maps` with both loops native, `regex-ish` and `strings` with none) |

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
