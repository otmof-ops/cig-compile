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
| `results/micro-every.tsv` | the rows behind the tables below |
| `results/compute-before.tsv`, `compute-after.tsv` | the 21 compute programs of cig-script's `bench/compute` before and after the plan stopped counting the `nop`s after an index instruction |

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

## The figures, old against measured

In the plan's units (15 = one plain instruction in the interpreter: 41.1 machine instructions, or 9.8 cycles).

| figure | in `COSTS` | by instructions | by cycles | how it was read |
|---|---:|---:|---:|---|
| `native` | 3 | 2.9 | 1.4 | `arith` over its nine, machine code |
| `interp` | 15 | 15 | 15 | the unit |
| two `steps` in a row, in the interpreter | 30 (two instructions) | 16 | | a turn of `base` (127.0) less two plain instructions: the fast loop counts the pair in one |
| `quick` (a kind the runtime has a path for) | 5 | 18 | 23 | `constant` |
| `quick_call`: a string built | 20 | 17 | -8 (noise: not a reading) | `build` less `constant` and `move` |
| `quick_call`: a method of a map | 20 | 30 | 32 | `has` less `constant` and `move` |
| a `mov` of a string, list or map, beyond the interpreter | 2 (a guess taken to hold 70 in 100) | 9 | 37 | `move`: the guess fails every turn, and the runtime runs the instruction |
| an index by a string, beyond the interpreter | -1 to 4 (an index form taken to hold 50 to 60 in 100) | 50 to 53 | 16 to 21 | `map-get`, `map-set` |
| `stretch` | 120 | 110 | 65 | `stretch` |
| `index_interp`, `index_native` | 30, 10 | 30, 11 | 44, 4 | `list-get` less `list-mod` |
| `field_interp`, `field_native` | 24, 8 | 30, 11 | 17, 1 | `field-get` less one plain instruction |
| `push_native` less `push_interp` | -40 | -48 | -16 | `push` less `move` |
| the `nop`s after an index instruction | 15 each in the interpreter, 3 as machine code | 0 | 0 | not counted, read from the source: the interpreter goes on past them (`past_nops` in cig-script's `src/vm/mod.rs`); machine code emits nothing |

Not measured here: `enter`, `out`, `begin`, `carry`, `view`, `guess` and `turns`. The loops this was made for are at a top level and entered once a run.

The rows of `results/micro-every.tsv` were counted before `count.py` held a program that has no `.expect` file to what its stage `b` program prints. A second pass with that check in place gave `ok` for all 28 rows and the same least counts to 0.26%. `costs.py` reads the thirteen programs of the base loop and passes over the four small loops.

## What was done with it

**One rule changed: the `nop`s after an index instruction are no items of a loop.** Nothing else in the plan moved, and no figure.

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
