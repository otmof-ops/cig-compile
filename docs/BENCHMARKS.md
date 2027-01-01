# Benchmarks

`cigcompile bench` runs the set below interpreted (`cig run`) and compiled, from fresh folders, and says which of the budgets in #14 they meet. The set and the harness are #30; the targets each later stage has to reach are in #42.

## How a benchmark is measured

1. **Output first.** Each implementation runs once, and its output is compared with the benchmark's `.expect` file. One that differs is WRONG, gets no time, and fails the run: a fast wrong answer is a bug, not a result.
2. **Samples.** Each side then runs until it has `--runs` samples (10 by default), or until it has three and has run for three seconds.
3. **Statistics.** The report gives the median, the 10th and 90th percentiles, the coefficient of variation, and the peak resident set. A side whose CV is over 5% is marked `~`, noisy. **The peak is the program's own.** It comes from one more run of each side that is not timed. On Linux `wait4` cannot give it: a child made by `fork` has resident what its parent holds of its own until it execs, and the kernel keeps that mark across the `exec`, so the figure is at least what the bench holds when it starts the program (on CI's tables the runtime's size plus 3 MB; a child of a process that holds 96 MiB reads 102.7 MB by `wait4` and 1.4 MB of its own). Before 0.4.1 every row read the bench's peak (24.7 to 28.4 MB); 0.4.1 let go of the runtime's bytes and set the child's mark back before `exec`, which took the bench's earlier peak out and left in what it still held, so every program under 19 MB read 19 MB (a hello 19.3 MB where its own peak is 11.3 MB). Now the run is traced by the bench just long enough to read the program at its exit: the program asks to be traced, the bench has it stop when it exits, reads `VmHWM` from its `/proc/<pid>/status` (the peak of the address space the program got at its `exec`, with nothing of the bench's in it) and lets it go. Where a process cannot be traced by its parent (a locked-down container) the figure is `wait4`'s after the mark is set back, and off Linux it is that run's `wait4`. The timed runs are started as before. `a_benchmarks_peak_memory_is_its_own_not_the_benchs` holds both halves: a buffer the bench still holds, and one it has freed. A program just written by `cigcompile build` can map its code in large page-cache folios on a kernel that has them (Linux 6.17 on ext4: hello 10.9 MB just built, 5.4 MB once the file is rewritten); both sides of a gate run just-built programs, so they compare like with like.
   **And what it touched.** One more run of each side, not timed, is read the same way with transparent huge pages off for the program (`PR_SET_THP_DISABLE`, set before its `exec`; Linux). A resident set is counted in the pages the kernel gave, and a runtime that asks for 2 MiB pages for its heap, as cig does past the heap's first 8 MiB, has a block there resident 2 MiB at a time from its first byte. So the resident set moves by whole pages with where a program's blocks happen to land, not with how much it uses. On the hosted runner (Linux 7.0, transparent huge pages `madvise`), compiled programs, what is their own:

   | program | touched, cig 1.21.0 → 1.24.0 | resident, cig 1.21.0 → 1.24.0 |
   |---|---:|---:|
   | `hello` | 0.6 → 0.6 MB | 6.3 → 0.6 MB |
   | `strings` | 7.2 → 6.6 | 14.4 → 18.2 |
   | `lists` | 6.2 → 6.4 | 18.4 → 11.7 |
   | `maps` | 7.1 → 7.5 | 16.0 → 14.8 |
   | `words` | 7.5 → 7.9 | 20.2 → 14.0 |
   | `regex-ish` | 13.2 → 15.1 | 22.2 → 22.7 |

   `strings` touches less on the newer runtime and is resident 3.8 MB more; on one runtime the same script read 13.7 MB interpreted and 18.2 MB compiled, and touched 6.8 and 6.6. With every page 4 KiB the peak is what the program touched. `--json` carries it as `touched_bytes` beside `rss_bytes`; the tables' `RSS MB` stays the resident set, what a run on that system really holds. Where the program cannot be read at its exit, or the kernel has no such switch, there is no `touched_bytes`.
   **And what of that is its own.** What a program touched is still mostly pages of files, for a small program: its own file's. How many of those the kernel maps is the kernel's choice, by how the file lies in the page cache, not the program's. One compiled hello, the same bytes, peaked at 12.8 MB as `cigcompile build` wrote it and at 6.0 MB written again 4 KiB at a time (Linux 6.17, ext4), and held 0.5 MB of its own both times; on cig 1.25.0, whose code is 0.6 MB larger than 1.24.0's, the first figure was 1.7 MB more and the second 0.3 MB less. So the same reading also gives `own_bytes`: the peak less the pages of files the program had mapped when it ended (`RssFile` and `RssShmem` of its `status`), or what it held of its own then (`RssAnon`) where that is more. That is the figure a change in the compiler or the runtime moves, and the one the memory gate holds a benchmark to; what it touched and its resident set are shown beside it.
4. **Conditions.** Every report starts with the CPU, cores, kernel, CPU governor, the cig and cigcompile versions, `CIG_SEAL_KEY` and the runtime's sha256.
5. **References.** `--ref` runs the Python, Node and Rust versions in `bench/ref/` too, where `python3`, `node` and `rustc` are installed (`rustc -O`), and gives cig's ratio to each. Each reference is held to the same `.expect` file, and to the rule CigScript's `bench/ref` sets out: the same program as its CigScript twin, statement for statement. They were rewritten to it on 2026-11-15, after a review found some of them doing in C or in a typed array what the CigScript program does in script (CigScript's `docs/BENCHMARKS-2026-11-15.md` has the review and a comparison with them: [BENCHMARKS-2026-11-15.md](BENCHMARKS-2026-11-15.md) here is its compiled side).

`--json` is for tools (it carries every raw sample, which the gates read) and `--markdown` for a pull request comment. `--set DIR` measures a folder of `<name>.cig` and `<name>.expect` instead of the set. CI runs the set on five machines on every pull request; a WRONG output there fails the build. A nightly run (`.github/workflows/bench.yml`) adds the references, posts the table to its summary and keeps the trend ([the gates](#the-gates)).

## The set

| benchmark | stresses | references |
|---|---|---|
| `hello` | start-up | Python, Node, Rust |
| `loop` | integer arithmetic in a counted loop (400k) | Python, Node, Rust |
| `fib` | calls and returns: `fib(25)`, 243k calls | Python, Node, Rust |
| `strings` | string building | |
| `maps` | map reads and writes | |
| `lists` | list building and reads | |
| `json` | JSON encode and decode | |
| `csv` | CSV parsing | |
| `files` | walking a tree of files | |
| `burn-big` | a 1,000-write burn and its journal | |
| `nbody` | float arithmetic, map fields, 20k steps | Python, Node, Rust |
| `trees` | allocation and recursion, depth 12 | Python, Node |
| `spectral` | nested float loops and calls, n = 100 | Python, Node |
| `mandel` | a float loop with an early exit, 160 × 160 | Python, Node, Rust |
| `fannkuch` | list index reads, writes and swaps, n = 8 | Python, Node |
| `closures` | closures made and called, 100k | Python, Node |
| `dispatch` | lambdas kept in a map, called by key, 150k | Python, Node |
| `sieve` | a 300k-element list of booleans | Python, Node, Rust |
| `words` | split, map counting, string compare | Python, Node |
| `regex-ish` | string find, replace and split over a megabyte of text (5 MB at 5x) | Python, Node |
| `json-deep` | a six-level nested document, parse and walk | Python, Node |
| `strbuild` | `s += piece` 10,000 times (50,000 at 5x), the quadratic trap a compiler turns into a builder | Python, Node, Rust |
| `richards` | a priority scheduler of tasks, mixed maps and control flow | Python, Node |
| `deltablue` | a constraint chain, method-heavy | Python, Node |
| `burn-mixed` | 40 burns of five writes each (200 at 5x): burn entry and exit, not just ops | |
| `orchestrate` | cig-orchestrator's own `orchestrate.cig`, 12.5k lines, run with `help` | |
| `startup-0` | start-up, no stdlib module touched | Python, Node, Rust |
| `startup-1` | start-up, one stdlib module | Python, Node |
| `startup-10` | start-up, ten stdlib modules | Python, Node |

The first ten are I/O, the journal and the standard library, where a compiler must not regress. The next nine are the classic compute benchmarks that steer stages B to D; the last ten are what the "still to add" set in #30 names (#45 and this issue): bulk string work, deep JSON, the quadratic strbuild trap, the Richards and DeltaBlue classics, a many-burn stress, the biggest real CigScript program, and start-up with zero, one and ten stdlib modules touched.

Every report names the references it ran: each of Python, Node and Rust with its version, or `not installed`. A tool that is not there leaves its column empty (a dash): a row is never made up.

### Allocation counts: `--alloc`

`cargo build --release --bin cig-runtime --features alloc-count` makes a bench-only runtime whose global allocator counts every allocation, the bytes asked for (a `realloc` counts as one allocation of its new size), and the most of those that were in use at one time, and writes the three numbers to `CIG_ALLOC_FILE` as the process exits. `cigcompile bench --alloc <that runtime>` runs each benchmark once interpreted and once compiled under it, checks the output is still right, and adds an `allocs` column (the interpreted one's count) and, for each side, an `allocs` object (`count`, `bytes`, `most`) to `--json`. The counts do not vary from run to run, so one run is enough, and they are the numbers the memory gate trusts. Where no benchmark leaves a count, `bench` says so and exits `1`: a column of dashes looks like one that was looked at. A release build of the runtime has no counter.

### The 1x and 5x pass: compute time apart from start-up

A benchmark marked `scaled` reads `args[0]` as a size and the harness runs it at two sizes (1 and 5): the slope between the medians, `(ms5 - ms1) / 4`, is reported as **compute ms** beside **wall ms**. A 1.6 ms process start then does not flatter Rust or hide a compiler's gains on small inputs. The slope reuses the existing `Stats` summary (no new statistics code), and a benchmark that does not declare `<name>.expect5x` is unchanged.

The six benchmarks that take a size argument are `regex-ish`, `json-deep`, `strbuild`, `richards`, `deltablue` and `burn-mixed`. `orchestrate` and the `startup-*` benchmarks have no natural size: they are timed at 1x only.

Two sizes differ from #30's table, on purpose. `strbuild` appends 10,000 times, not 100,000: the copy is quadratic at stage A, so 100,000 (and 500,000 at 5x) would take seconds to minutes a sample; the 1x to 5x slope shows the trap as plainly. `burn-mixed` has no hops: a hop is a process start, which `files`, `burn-big` and cig-script's own sets time, and it would hide the burn's own entry and exit.

### `orchestrate`: the biggest real program

`orchestrate` is cig-orchestrator's own `orchestrate.cig`, the copy the differential suite already carries in `tests/corpus/cig-orchestrator/` (12.5k lines), run with `help`: the whole program is read, checked and started, and one command answers. Its `.expect` is that copy's help text. It times what a large program pays to start, interpreted and compiled; `cigcompile bench --orchestrate <file>` still times a full build of any copy.

## Lists of a few items: `bench/small`

Most lists that a program makes have a handful of items, and many of them none. What one of these costs is a few tens of cycles, so an instruction more or a question in the wrong place shows there, and nowhere in the set above. `bench/small` has 38 programs of a few lines that each make such a list in every turn, hand one over or read one: an empty list, a pair, a stack that runs empty, what `map`, `filter`, `split` and `sort` give.

[`pairs.py`](../bench/small/pairs.py) runs them by two or more builds of cig and its compiler, and sets each beside the first one:

```
bench/small/pairs.py BASE NEW        # folders with cig, cig-cherry and cigcompile
bench/small/pairs.py BASE NEW --only pair,stack --ways warmed --rows runs.tsv
```

It counts the processor's cycles outside of the kernel (`perf stat`), of each program as `cigcompile` builds it with no runs before it, and under `cig run` once its machine code is kept. Each is run over three paths of different lengths, since that moves its memory. Every run has to end by itself and print what its `.expect` file says, and none has a limit to its steps. The script ends with status 1 if a program takes more than 1.02 of the first one's cycles, or all together more than 1.00.

It's for two builds on one machine, and not for a check of every pull request: whoever changes how lists are made, lie or go runs it before and after ([0057](decisions/0057-a-list-of-one-kind-is-read-where-its-numbers-lie.md)).

## Stage A, measured

The table below is cig 1.15.0's, measured with the references as they were before the rewrite of 2026-11-15; [BENCHMARKS-2026-11-23-stage-c.md](BENCHMARKS-2026-11-23-stage-c.md) is the first reading of stage `c`'s native code, on three programs made of the functions it compiles; [BENCHMARKS-2026-11-15.md](BENCHMARKS-2026-11-15.md) measures cig 1.24.0 and stage `b` programs against the rewritten ones.

`cigcompile bench --ref --runs 5`, cig 1.15.0, on an Intel Core Ultra 7 255H (16 cores, Linux 6.17, governor powersave), Python 3.12, Node 18 and Rust stable; medians in ms:

| benchmark | interpreted | compiled | Python | Node | Rust | cig ÷ Python |
|---|---:|---:|---:|---:|---:|---:|
| `hello` | 9.8 | 8.9 | 24.0 | 150.6 | 1.8 | 0.4× |
| `loop` | 209.7 | 196.7 | 93.9 | 189.7 | 2.8 | 2.2× |
| `fib` | 166.1 | 158.7 | 40.2 | 162.7 | 2.3 | 4.1× |
| `nbody` | 1196.4 | 1175.2 | 177.8 | 186.4 | 4.2 | 6.7× |
| `trees` | 752.5 | 761.4 | 162.9 | 201.2 | | 4.6× |
| `spectral` | 508.0 | 512.5 | 113.8 | 192.4 | | 4.5× |
| `mandel` | 901.4 | 931.0 | 253.2 | 177.7 | 6.4 | 3.6× |
| `fannkuch` | 818.2 | 804.2 | 142.5 | 185.6 | | 5.7× |
| `closures` | 155.1 | 144.0 | 57.8 | 176.7 | | 2.7× |
| `dispatch` | 219.6 | 222.1 | 66.1 | 197.0 | | 3.3× |
| `sieve` | 448.1 | 442.1 | 113.3 | 186.8 | 3.3 | 4.0× |
| `words` | 116.8 | 103.8 | 46.5 | 193.3 | | 2.5× |

The tree-walking interpreter is 4.0× slower than CPython at the median of the eleven. It starts faster than both Python and Node. Compiled and interpreted are the same speed, as stage A must be: a program is the interpreter. (Node 18's start-up on this machine, about 150 ms, makes the Node column mostly start-up; #30's numbers were taken with Node 22.)

## The gates

Both sides of a gate are `--json` results; nothing in a gate runs a program.

| gate | runs | trips when | exit |
|---|---|---|---|
| regression, per benchmark (`--against`) | every pull request, the fast set | a non-noisy benchmark's median is more than **5%** slower than `main`'s and a one-sided Mann-Whitney test of the samples says it is real (p under 0.05) | 1 |
| regression, the set (`--against`) | every pull request | the geometric mean of the ratios, over the non-noisy rows, is more than **2%** slower and the same test over all their samples (each divided by its row's `main` median) says it is real | 1 |
| memory (`--against`) | every pull request | what a benchmark held of its own (its peak with transparent huge pages off, less the pages of files it had mapped, "How a benchmark is measured"), or its allocation count where both sides have one, is more than **10%** over `main`'s (and over 1 MiB, or 1,000 allocations: a few KB on a tiny program is not a leak). What it touched and its peak resident set are in the table beside it and are not held to: the first moves with how the program's own file lies in the page cache, the second by whole 2 MiB pages. Where a side has no figure of its own (results from before it was read) the row is held to what both touched, and where one has neither (a system that cannot give them) to the resident set, as it was. **A difference has to show in every round:** where a side's rounds are pooled, the pull request's lowest reading is held against `main`'s highest, and those are the two figures the table shows | 1 |
| trend (`--trend`) | nightly | the set's geometric mean is more than 0.5% slower than the night before, **five nights in a row** | 1 |

A benchmark whose CV is over 5% on either side is **noisy**: it is in the table, marked `noisy, not gated`, and never fails a run. A slowdown the test cannot tell from the samples' own spread is `not significant`, and not gated. A side with fewer than five samples is gated on its medians alone.

**Interleaved.** `bench-gate.yml` builds `main` and the pull request, runs the fast set on each in turn, three rounds (main, pull request, main, pull request, ...), and pools each side's rounds (`--against` and `--current` repeat). A runner that warms up, throttles or has a noisy neighbor does it under both. The table (Markdown) goes to the job summary and to the pull request. While `main` has no `--against` of its own, the job says there is nothing to compare with and does not pass by default.

**On cache lines.** Both sides are built with every function on 64 bytes (`-align-all-functions=6`). Whatever a pull request changes moves every function behind it, and one that is the same to the last byte then lies otherwise within its lines. On one pull request that was `closures` on the tree-walker, 5% slower on two machines, by the same instructions ([#161](https://github.com/otmof-ops/cig-compile/issues/161)).

**By the work.** Lines are not enough: a set whose mean had not moved (+0.3%) still had three rows 5 to 6% slower and one 9% faster, on programs neither side had touched. So each side also counts what a program executes (`bench --count`, by valgrind: the hosted machines have no counters). A row over the limit fails when it does more, 2% at least, or takes more than twice the limit longer. One that does the same work is said in the table and not gated. The geometric mean has no such exception: where code lies does not slow a whole set.

**Memory, over the rounds.** A side's memory readings are not pooled into one figure: the gate keeps the lowest and the highest of its rounds, and holds the pull request's lowest against `main`'s highest, so a difference has to show in every round. Before 0.5.0 it compared the highest of each side, and one reading could fail a row. It did: a pull request that changed version numbers and documents read `strings` interpreted at 13.6 MB in each of `main`'s three rounds and at 17.6 MB in one of its own, the same pinned runtime (by sha256) running the same script on both sides. On the hosted runner (Linux 7.0) that reading moves between those two values from run to run; on the test machine (Linux 7.2) thirty runs of the same reading stay within 0.5 MB (13.5 to 14.0). The cost of the rule: on a row whose reading moves like that, a real change smaller than the movement is not seen. What moves is not settled: 4.0 MB is two 2 MiB steps, and a probe of that runner saw the pages of the program's own file read 6.4 MB in one run of this script and 9.9 MB in another (the two runs had different huge-page settings), so a figure without the file's pages is the next thing to try.

**Trend.** `bench.yml` runs nightly: the set against its references, then `bench --json` into `history/<date>.json`, joined with the last run's history, kept as the `bench-history` artifact (thirty nights, 90 days), and `bench --trend history` fails the run at five slower nights. The step is 0.5% and the length five because #30 says "five nightlies in a row each slower" and a night-to-night difference under the harness's own noise is the same night. The nightly also runs `references_agree_with_the_expect_files`.

### Compiled peak memory: the budget

The memory gate holds a pull request to `main`; the budget holds a compiled program to a number (CigCompile 1.0 row 6). `cigcompile bench` reports it with the other budgets, and `--budgets` fails the run when it is missed:

| what | budget | held | measured |
|---|---|---|---|
| memory of its own that a compiled hello holds at its peak, real run | under 2 MB | Linux, from the first cig after 1.21.0 | 0.5 MB; 6.6 MB on cig 1.21.0 as released, whose heap was in 2 MiB pages |

The figure is read from the hello's own address space, at its exit (see "How a benchmark is measured"), and the row says its peak and the two parts: what the program holds of its own, and the pages of its files that the kernel has mapped, for example `15.2 MB (0.5 MB of its own, 14.6 MB of its files' pages)`. The second part is the kernel's: it maps a file in pieces as large as it likes, and they are the same pages for everyone who runs the program. Until 31 December 2026 the budget was on the peak, at 14 MB, between the 11.3 MB of a runtime whose heap starts in small pages and the 17.4 MB of cig 1.21.0 as released. As the runtime grew from 16.2 to 19.4 MB the mapped part went from 10.7 to 13.2. Then a change of a few functions that a hello never calls made it 14.6 on the same kind of machine, and 8.3 where it was 8.1 on another kind. The program's own part, which the budget was made for, went from 0.7 MB to 0.5. Where the program could not be read at its exit the row says `not measured` and is not held: `wait4`'s figure would count what the bench holds.

On cig 1.21.0 as released the row is shown and reads `not yet`: a hello has 6.6 MB of its own there, and no change in the compiler can bring it under. The runtime's own share is held in cig-script (`tests/heap_pages.rs`: a dry-run hello under 9 MiB, and the heap's first 8 MiB in 4 KiB pages). Data-heavy programs are held by the memory gate, against `main`.

### Tests

| test | what it holds |
|---|---|
| `every_benchmark_has_an_expect_file` | every benchmark has its output, and each reference a benchmark |
| `a_wrong_output_fails_before_timing` | a benchmark that prints something else gets no time and fails the run |
| `a_noisy_benchmark_is_not_gated` | a 25% slowdown on a benchmark with a CV over 5% is said, not failed |
| `the_regression_gate_trips_at_five_percent` | a planted 8% slowdown in one of nineteen quiet benchmarks fails, 3% does not |
| `the_geomean_gate_trips_at_two_percent` | every benchmark 3% slower fails the set, 1% does not |
| `the_regression_gate_stays_quiet_on_noise` | 200 seeds of the same program measured twice: no failure |
| `the_memory_gate_trips_over_ten_percent` | peak RSS and allocations |
| `the_memory_gate_holds_to_what_was_touched_where_both_sides_have_it` | a resident set that moved by whole pages does not fail a row whose touched memory did not; touched memory over the limit does; a side read the old way leaves the resident set to decide |
| `the_memory_gate_holds_to_a_programs_own_memory_where_both_sides_have_it` | the rows the rule was written for: a hello that touched 11.6 MB on `main` and 13.1 on the pull request, all of the difference pages of its own file, and held 0.5 MB of its own on both, does not fail; its own memory over the limit does, with what it touched level; a side read the old way leaves what both touched to decide |
| `a_memory_difference_has_to_show_in_every_round` | the row the rule was written for: 13.6 MB in each of `main`'s three rounds and 17.6 in one of the pull request's does not fail; 17.6 in every round does, unless `main` read it too |
| `what_a_program_touched_is_not_rounded_to_huge_pages` | a program that writes one byte in each of sixteen 2 MiB pages holds sixteen small pages with transparent huge pages off (Linux) |
| `a_benchmarks_peak_memory_is_its_own_not_the_benchs` | a row's peak is the program's, not the bench's (Linux) |
| `a_compiled_hello_over_its_memory_budget_is_missed` | the compiled hello's memory budget |
| `the_regression_gate_trips_from_the_command_line` | `--against` and `--current` exit codes, pooling, a file that is not a result |
| `the_nightly_trend_fails_after_five_slower_nights` | five fail, four do not, a faster night ends the run |
| `the_markdown_report_renders` | the pull request table |
| `references_agree_with_the_expect_files` | Python, Node and Rust print the `.expect` output (nightly; `--ignored`) |

The gate tests plant their slowdowns in saved results, so that they hold whatever a change does to a program's speed.

## On the family's harness: `bench/bench.toml`

`cigcompile bench` is a front end of `cig bench` ([docs/BENCH.md](https://github.com/otmof-ops/cig-script/blob/main/docs/BENCH.md) in cig-script), the one benchmark tool of the family. This repository's manifest, `bench/bench.toml`, measures what only a compiler has:

| group | cases | measures |
|---|---|---|
| `build` | `build` of hello and of the whole set, a rebuild with nothing changed, `-O0`, `-O1`, `-O2` | wall, rss, and with `--timings` the phases |
| `programs` | each of 21 programs of the set, interpreted (`cig run`) and compiled | wall, rss, and with `--syscalls` the calls |
| `start-up` | a compiled hello, and the interpreter's | wall |
| `size` | the file a build writes, for hello and nbody | `file:` bytes, reported, not gated (#14's 4 MB is not met yet) |
| `artefacts` | `--sbom`, `--sign`, `--emit oci`, `--emit deb`, `verify`, `audit` | wall |
| `passes` | each pass alone on a generated 10,000-line script | wall |

```sh
cigcompile bench --manifest bench/bench.toml                  # every case
cigcompile bench --manifest bench/bench.toml --group programs # one group
cigcompile bench --group programs --syscalls                  # where the calls went
cigcompile bench --timings                                    # the build's phases
cigcompile bench --watch                                      # rebuild and rerun on a change
cigcompile bench --against origin/main                        # A/B against a ref, a release or a binary
```

Asking for any of `--watch`, `--timings`, `--stats`, `--syscalls`, `--manifest`, `--group`, or `--against` with a ref, a release or a binary (not a saved `.json`) runs the manifest through `cig bench`, with its statistics, its A/B and its live mode. `--runs` is its `--samples`, and `--only`, `--markdown` and `--json` are its own. **The flags the set harness had keep working, on the set harness, unchanged:** `--runs`, `--ref`, `--markdown`, `--json`, `--set`, `--runtime`, `--budgets`, `--orchestrate`, `--alloc`, `--only`, and `--against` with `--current` or `--trend` (the regression gate on saved results). `--cig PATH` names a cig that has `cig bench`; by default it is the runtime programs are built on. A cig without `bench` is said, with the flags that need no cig, and exits 3.

**The set is the pinned cig's.** The 21 programs and their expected output are cig's `bench/compute`; `bench/set.sh` copies them from `$CIGSCRIPT_SRC/bench/compute` (the manifest sets it to `../../CigScript`, where CI checks cig out) after holding every file to its sha256 in `bench/set.sha256`. A file that differs, or is missing, is a refusal naming it (exit 3). The `bench/*.cig` files the set harness reads are unchanged for now.

**Both sides run one runtime.** The front end puts the runtime first on the `PATH` as `cig`, so `cig run x.cig` runs the bytes a program built here carries; `bench/prep-program.sh` builds each program on that `cig` and refuses unless `cigcompile verify --runtime` finds exactly those bytes at its front. A gap between a program and its script is then the compiler's work and nothing else.

**The allocator is named.** `--syscalls` runs one extra run of each case under `strace`. A compiled-against-interpreted pair where one side maps and unmaps at least ten times as much as the other (and 100 pairs more) is reported as `allocator, not the compiler`: both sides run one runtime, so the program is not what is faster (cig-script#153's nbody: 400,507 mmap/munmap calls against 78). It is a sentence, never a failure.

**Phases.** A build writes the phases `--timings` prints (read, index, check, pin, runtime, assemble, hash, write, sbom) to the descriptor `CIG_TIMINGS_FD` names, as v1 lines (`{"v":1,"product":"cigcompile","phase":"check","ms":0.5}`), summed over the scripts. The descriptor alone is enough; with neither it nor `--timings` nothing is written. Time outside those phases (loading the runtime, mostly) is the reader's `other`.

**Not in the manifest yet:** `build --watch` reacting to one change (a case cannot wait on a process that never ends: use `cigcompile bench --watch`), the build of `orchestrate.cig` (`--orchestrate` keeps it), a program refusing with E1050 to E1055, the IR's size before and after a pass, and the 4 MB gate. The set harness is the default for a bare `cigcompile bench` until a cig with `cig bench` is the pin.

The nightly run is `.github/workflows/bench-nightly.yml`, on cig-script's reusable workflow, with the results on the `bench-history` branch. Timings are reported, never gated.

| test | what it holds |
|---|---|
| `cigcompile_bench_flags_still_work` | every flag of today's `--help` is still there and runs the set harness, none of them reaching `cig` |
| `the_new_flags_are_handed_to_cig_bench` | the new flags reach `cig bench` as written, with the runtime first on the `PATH` |
| `set_comes_from_the_pinned_cig` | the manifest's 21 programs are in `set.sha256`; the pinned cig's files match it; a changed byte or a missing file is refused |
| `same_runtime_for_both_sides` | the program carries the sha256 of the runtime `cig` is; another runtime is not accepted |
| `allocator_gap_is_named` | a planted mmap thrash on one side is reported as the allocator's, and a quiet pair is not |
| `build_phases_on_the_fd` | `CIG_TIMINGS_FD` gets the rows `--timings` prints, with the same times |

## What the later stages must reach

The full table is in #30 and #42. In short:

| target | stage B | stage C | stage D |
|---|---|---|---|
| set median against the tree-walker | at least 3× | at least 15× | at least 40× on typed code |
| against CPython, set median | parity | 3× faster | |
| `hello` start-up, compiled | 5 ms | 3 ms | 2 ms |
| `hello` size | 4 MB | 4 MB | 3 MB |

`cigcompile bench` builds each program with no `--stage`, as a user builds one, and its table says the stage each is: `c` where the target and the runtime allow it and something of the script compiles, else `b`. So the regression gate (a benchmark 5% slower than `main`) sees what a pull request does to the code that runs, and is proven on planted slowdowns besides.
