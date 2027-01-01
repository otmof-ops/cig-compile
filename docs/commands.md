# Commands

```
cigcompile build [path] [-o out] [--target T] [--runtime cig] [--check]
                 [--stage a|b|c] [--args direct]
                 [--emit cir|cir-opt|bc|oci|deb] [-O 0|1|2] [--passes a,b,...] [--passes-diff]
                 [--remarks] [--timings[=FILE]] [--json-progress] [--sbom]
                 [--sign <key>] [--pass] [--watch]
                 [--pkg-version V] [--pkg-maintainer "Name <email>"] [--pkg-description TEXT]
cigcompile test [path] ...    # same build flags; then runs the plan both sides and compares
cigcompile clean [path] [-o out] [--target T] [--force]
cigcompile targets
cigcompile fetch [--target T]... [--all]
cigcompile bench [script] [--set DIR] [--only NAMES] [--runs N] [--ref] [--markdown] [--runtime cig] [--budgets] [--orchestrate SCRIPT] [--alloc RUNTIME] [--count VALGRIND] [--against JSON]... [--current JSON]...
cigcompile bench --trend DIR
cigcompile audit <program>
cigcompile verify <program> [--script s.cig] [--runtime cig]
                            [--signature <sig>] [--allowed-signers <file>] [--identity <id>]
                            [--pass <program>.pass]
cigcompile report [ciginstaller bug options]
cigcompile reduce <script> [-o out] [--runtime cig] [-- command...]
cigcompile package --brew|--scoop [--manifest FILE]
                   [--name N --version V --homepage URL --license SPDX --description TEXT]
                   [--asset TARGET=URL,SHA256]... [-o OUT]
cigcompile --version
cigcompile help [command]
```

Global flags apply to every command: `--json` for machine-readable
output on stdout, `--plain` for the same information without the
catchphrases (also `CIG_PLAIN`), `--no-color` to turn colour off (also
`NO_COLOR`).

A build names the machine by its target triple
(`x86_64-unknown-linux-musl`, `aarch64-apple-darwin`...), as
`cigcompile targets` lists them. With no `--target` a build goes to
this machine.

### `cigcompile report`

`cigcompile report [options]` is the short way in to
`ciginstaller bug cigcompile`: it runs that with your options, shows what
it prints and exits with its exit code. Run `cigcompile reduce` first, so the
report carries the smallest script that still shows the problem. With no
ciginstaller on `PATH`, in `$CIGSCRIPT_HOME/bin` or in `~/.cigscript/bin` it
says so, prints how to get one and exits `127`. Until your ciginstaller has
`bug`, file [a bug report](https://github.com/otmof-ops/cig-compile/issues/new?template=bug-report.yml).
Messages that ask you to report a bug name the same two commands.

## Installing, updating and removing

cigcompile has no commands for these; [ciginstaller](https://github.com/otmof-ops/cig-installer#install)
does them: `ciginstaller install pack builder`, `ciginstaller update` and
`ciginstaller uninstall cigcompile`. `ciginstaller doctor --tools` shows
what cigcompile makes of its own runtime and caches.

Pins are the installer's too. `cigar = "1.0"` in `cigar.toml` (or a
`.cigar-version`) makes the installer run the cigcompile of the carton that
holds that cigar, so a project pinned to 1.0 keeps building with 1.0 after 1.1
is installed. cigcompile never reads a pin; [decision 0003](decisions/0003-pins-and-trial.md)
says why, and `cigcompile trial` is how to see what a newer one changes first.

## Building

### `cigcompile build`

Check each script (as `cig check` does) and write it as a program. A
`.cig` path builds that one script; a folder builds every `.cig` at its
top level. The default output path is `./<name>` for one script, and
`<folder>/bin/<name>` for a folder; `-o` overrides it.

Where other machines' programs go when a folder builds for another
target: `<folder>/bin/<triple>/<name>`.

#### `.cigar` files and `--strength`

`cigcompile build x.cigar` takes a CigarScript file
([cigar-script](https://github.com/otmof-ops/cigar-script)). The file is
checked by the `cigarscript` crate, at the strength it declares on its first
line (`strength mild | medium | full`; none is mild), and the program carries
the CigScript it lowers to, so it runs on the same cig as any other program.
A `.cig` path builds exactly as before. A folder build takes both kinds.

- `--strength` overrides the declaration. Turning **up** never breaks a file:
  every CigScript script is mild CigarScript, and builds the same at `medium`
  and `full`. Turning **down** is checked: `cigcompile build m.cigar
  --strength mild` on a file that uses a record lists every use above mild,
  each with its line and column (`E1101`), and exits `2`.
- A mild file may `use` a medium or full module. The module is checked at its
  own strength, and the program stops with `E1210`, naming the parameter, when
  a value the mild file passes does not fit a typed parameter.
- **`strength full` asks once per project.** The first build of a full file in
  a project explains what full asks of the writer and asks whether to go on. A
  yes is remembered in the person's state (`$XDG_STATE_HOME/cigar/full-warning`),
  keyed by the project's root, never in the project; a no stops the build and is
  not remembered. A build with no terminal never asks: it goes on, says once that
  it did not ask, and remembers nothing. `strength_full_warning = off` in
  `$XDG_CONFIG_HOME/cigar/config` turns the notice off. `--check` never asks.
- The program records the file's name (`x.cigar`) and carries the lowered
  CigScript; `--sbom` names the file as written, by sha256. The program of a
  medium or full file also carries the file as written, with the lowering's
  map of it (section `written`).
- **The program does what `cigar run x.cigar` does**: the same output, the same
  errors and exit code, the same files, and for a burn the same journal and the
  same files after `cig unburn`, at every strength and with either back end
  ([the comparison](how-it-works.md#the-cigarscript-comparison)). What cigar's
  check warns of is said by the build, on every build, where `cigar run` says
  it on every run.
- **What the file declares is compiled as guesses** (stage `c`; decision
  0022). The types cigar's checker knows (a parameter's, a `stick`'s, a
  list's element, a record's field) tell the machine code what to expect
  where the bytecode alone does not say: it compares the value's type where
  the value is made and goes on in the bytecode when it is another. A type
  that does not hold at run time costs that compare and changes no result.
  The program carries what was guessed in a section of its own (`guesses`),
  which `verify` compiles it again from and nothing that runs it reads;
  `--json` says how many functions have such a guess (`native.guessed`), and
  so does the program's record (`guessed`).
- **A run-time error is shown where the file was written**, as `cigar run`
  shows it: the line, the column, the line's text and the caret are the
  file's, in text and under `--json`. Text the lowering wrote in place of the
  file's is shown as the whole line it stands for.

Flags:

| flag | does |
|---|---|
| `-o, --out <path>` | one script's program path, or the folder for a folder build |
| `--target <triple>` | the machine the program is for; `cigcompile targets` lists them |
| `--runtime <path>` | the cig to append to, instead of the one found |
| `--strength mild \| medium \| full` | for a `.cigar` file, check it as if it declared this strength; see [`.cigar` files](#cigar-files-and---strength). A `.cig` script is always mild and ignores it |
| `--check` | parse and check; write nothing, need no runtime |
| `--emit cir \| cir-opt` | the verified IR instead of a program; see [IR and passes](#ir-and-passes) |
| `--stage a \| b \| c` | Without the flag a build makes the fastest program it can: stage `c` where the target loads native code, its runtime runs it and something of the script compiles to it, else stage `b`, else stage `a` for a script that does not lower. `c`: native code, or an error. It is refused (`E1011`) where the target loads no native code or the runtime runs none; a script with nothing that would run faster as native code is the stage `b` program, with a note. `b`: the program runs the bytecode its script lowers to on cig's VM, and a script that does not lower is refused (`E1010`) naming the construct and its line. `a`: it runs its script on the tree-walker. See [stages](#stages) |
| `--backend auto \| flint \| cranelift` | what makes a stage `c` program's machine code: cig Flint, cig's own back end ([decision 0011](decisions/0011-our-own-back-end.md)), or Cranelift, each for x86-64 and for aarch64. `auto`, the default, takes the one `cigcompile targets` lists first for the target: Flint, on x86-64 ([decision 0016](decisions/0016-our-own-on-x86-64.md)) and on aarch64 ([decision 0024](decisions/0024-our-own-on-aarch64.md)). The program's record names it, and [`verify`](#cigcompile-verify) compiles again with it. Without the flag `CIG_BACKEND` says it, for one run |
| `--args direct` | every argument on the program's command line is its script's, flags included (`tool --version`), and the program takes no run flags: the build's name for what a script says with `pack { ".", own_flags: true }`. A script that says it needs no flag |
| `--emit bc` | the bytecode the IR lowers to, verified and disassembled: what a stage `b` program carries; see [IR and passes](#ir-and-passes) |
| `--emit oci` | the program, and beside it an OCI image of it; Linux targets only |
| `--emit deb` | the program, and beside it a `.deb` that installs to `/usr/bin/<name>`; Linux targets only |
| `-O 0 \| 1 \| 2` | the optimization level: `0` lowering only; `1` (the default) and `2` run every pass there is. A stage `b` program's bytecode is lowered at it, and every program records it (`opt`) |
| `--passes a,b,...` | run exactly these passes, in this order, for bisecting (`fold-consts`, `copy-prop`, `sccp`, `dead-pure`); they shape `--emit` and `--remarks`, and a program is still lowered at `-O`'s level |
| `--passes-diff` | with `--emit`, a unified diff of what each pass changed, or that it changed nothing |
| `--remarks` | each pass says on stderr what it did or left alone; `--json` writes them as JSON lines. Costs nothing when off |
| `--timings[=FILE]` | a phase-by-phase table on stderr (read, index, check, pin, bytecode, runtime, assemble, hash, write, sbom); `=FILE` also writes a Chrome trace for `chrome://tracing` or Perfetto |
| `--json-progress` | one JSON object a line on stderr (`start`, `script`, `phase`, `built`, `done`), for an editor or a window |
| `--sbom` | a CycloneDX 1.5 file beside each program, `<program>.cdx.json`, naming its runtime and script by sha256, with no time and no build path in it |
| `--sign <key>` | a detached SSH signature beside each program (and the SBOM, with `--sbom`); see [shipping](shipping.md) |
| `--pass` | a program pass beside each program, `<program>.pass`: a sealed pass from this machine's tin naming the program by sha256, its script, its cig, what built it and its target (and the SBOM's sha256, with `--sbom`); see [shipping](shipping.md#program-passes---pass) |
| `--watch` | build, then build again on every save, until Ctrl-C |
| `--pkg-version V` | with `--emit deb`, the control file's Version (default `0.0.0`) |
| `--pkg-maintainer "Name <email>"` | with `--emit deb`, the control file's Maintainer (default `cigcompile <nobody@localhost>`) |
| `--pkg-description TEXT` | with `--emit deb`, the control file's Description |

Where programs go, and how a build decides:

- **One script**: `./<name>`, with `<name>` the script's stem, or the
  `.exe` of that for a Windows target. `-o` names it directly.
- **A folder**: every `.cig` at the top level becomes a program under
  `<folder>/bin/`. For other targets it goes to
  `<folder>/bin/<triple>/`. `-o DIR` renames the `bin` folder.
- Every write is to a temporary file beside the output and renamed over
  it. A build that stops halfway leaves the old program there, or none.
- A build with `--sign`, `--pass`, `--sbom`, `--emit oci` or `--emit deb` writes
  every output to a staging folder beside `--out` first and moves them
  into place only when every step has succeeded: see [shipping a
  program](shipping.md#all-or-nothing-staging).

Progress: `compiled <script> -> <path> (<size>, cig <v> for <triple>)`,
then `  sha256 <hex>`. A build that changed nothing says `up to date:
<path> (<size>)` instead; it reads neither the runtime nor the program.

### `cigcompile test`

Build, then run each program and its script with `--dry-run` and
compare the plan, the output and the exit. The same build flags apply,
so `cigcompile test <folder>` tests every script in it. A script that
agrees with its program:

```
same     hello.cig (dry run: the same plan, output and exit)
```

A script that differs is named, and the exit is `1`.

A program does what its script does at every stage, so a difference is
a bug in the compiler, or in the runtime it fetched. Keep its output and
`cigcompile reduce` cuts the script down to the smallest one that still
shows the problem.

### `cigcompile trial`

`cigcompile trial <new> [--project <dir>] [--differential <dir>]` is for before
a project trusts a newer cigcompile. `<new>` is a carton, as `ciginstaller pin
carton` takes it (`0.2`), and it must be installed already. cigcompile asks the
installer where that carton's cigcompile is, then this one and that one both
build a scratch copy of the project (yours is not written to) and run its
tests. Compared: the output and exit of `test`, and the plan of each program
run with `--dry-run`. With `--differential <dir>`, the scripts in that folder
are built and really run by both and compared too, when `--target`, `-O`,
`--passes`, `--strength` and `--emit` read the same on both; if one differs the
trial says which and skips it.

The differences print first, each as a diff, then a summary, then the command
that would trust the new version (`ciginstaller pin carton <new>`). The trial
pins nothing. Exit `0` when nothing differs, `1` when something does, `3` when
it could not run (no such carton, no scripts), `127` with no ciginstaller.
`--json` prints one object: `same`, `checks`, `differences`, `notes`.

### `cigcompile clean`

Remove the programs a build of this path wrote, and nothing else. A
program whose bytes are not the ones the build index recorded there is
kept, and said:

```
kept bin/hello: a program, but not one this cigcompile wrote there
  (compiled from hello.cig, sha256 614523912f57...); --force removes it
```

`--force` takes a program compiled from a script of the same name even
when this cigcompile did not write it there (a build index that was
cleared, or one from another checkout).

### `cigcompile targets`

Every machine cig is released for, and the runtime cigcompile found for
this one:

```
x86_64-unknown-linux-musl        linux-x86_64     stage C  flint or cranelift  run on its own runner                        this machine; runtime /home/you/.cigscript/cigcompile/runtimes/1.26.0/linux-x86_64/cig
aarch64-unknown-linux-musl       linux-aarch64    stage C  flint or cranelift  run on its own runner
armv7-unknown-linux-musleabihf   linux-arm        stage B                      built, not run
aarch64-apple-darwin             macos-aarch64    stage B  flint or cranelift  run on its own runner  no box (E777, E763)
...
```

The columns: the target triple, the release-asset short name, the
best stage a build with no `--stage` makes there, what can make the
machine code of a stage `c` program (`--backend`; the first is the one
that is taken, and there is none where a program loads no native code),
how CI proves its
programs (run on its own runner, run on both Macs for universal2, or
built and not run where there is no runner), and what a program there
lacks (`no box` on every target that isn't Linux; see [how it
works](how-it-works.md#the-box-is-linuxs)).

The stage is `C` where a program loads native code (Linux and macOS on
x86-64 and aarch64, Windows on x86-64) and its runtime runs stage
`c` programs, and `B` everywhere else. For this machine the runtime is
the one a build here would use; for every other machine, and for this one
when a build would fetch, it is cig's release of the pinned version. cig
1.26.0's release runs stage `c` on Linux, and the next one on Windows and
macOS too; a runtime found here that does not makes this machine's row
say `B`.

`--json` prints the same as objects, with the stage as a build's own
`--json` says it (`"stage": "b"`), the back ends as `backends` and the
one that is taken as `backend`.

### `cigcompile fetch`

Fetch cig's release for one or more machines ahead of time, so a build
later needs no network. `--target` can be passed more than once;
`--all` fetches every machine.

Each asset is kept at
`<cig home>/cigcompile/runtimes/<version>/<asset>/cig` and accepted
only at the sha256 this compiler was built knowing. See [how it
works](how-it-works.md#pinned-digests).

Each line says where the runtime is kept and which stages of program
it runs, read from the file's own bytes:

```
x86_64-unknown-linux-musl        /home/you/.cigscript/cigcompile/runtimes/1.26.0/linux-x86_64/cig  runs stages a, b and c
```

`--json` carries them as `"stages": "abc"`, and the bytecode it reads as
`"bytecode": 3`. A runtime that does not run stage `c` makes stage `b`
programs at best, and one that reads another bytecode than this
cigcompile writes makes stage `a` programs: see [stages](#stages).

### `cigcompile bench`

Run the benchmark set, interpreted and compiled, and say how the stage
that exists meets the budgets. Also takes one script to bench on its
own, with `cig run <script>`'s output as the expected result. See
[benchmarks](BENCHMARKS.md) for the set, the measurement and the
references.

Flags:

| flag | does |
|---|---|
| `[script]` | one script to bench on its own, through the same harness as the set |
| `--set DIR` | benchmarks from this folder (`<name>.cig` beside `<name>.expect`) instead of the set |
| `--runs N` | the most samples per side (default 10; stops sooner once it has three and has run three seconds) |
| `--ref` | run the Python, Node and Rust references too, where they are installed |
| `--markdown` | a Markdown table, for a pull request comment |
| `--runtime <path>` | the cig to build and run with |
| `--budgets` | exit `1` when a budget that applies to this stage is missed |
| `--orchestrate <script>` | also time a full build of this script (#14's 10 s budget for `orchestrate.cig`) |
| `--only a,b,c` | only these benchmarks of the set (the pull request job's fast set) |
| `--alloc <runtime>` | allocation counts: one run of each benchmark, interpreted and compiled, under a runtime built with `--features alloc-count`: how many allocations (the `allocs` column), how many bytes, and the most bytes at one time. A runtime that does not count gives a dash, never a zero, and where no benchmark has a count `bench` exits `1` |
| `--count <valgrind>` | the instructions each program executes, interpreted and compiled: three runs of each under this valgrind, the one in the middle. `--against` reads them: a row over the limit that does no more work than `main`'s (2%) lies elsewhere in memory, and is said and not gated, up to twice the limit |
| `--against <json>` | the regression gate: compare with a result saved from `main` by `--json`; repeat the flag to pool interleaved rounds. Exit `1` when it trips (below) |
| `--current <json>` | with `--against`: this pull request's saved results instead of a run; nothing is run |
| `--trend <dir>` | the nightly trend gate over a folder of dated `--json` files; exit `1` after five slower nights in a row. Nothing is run |
| `--auto` | the auto gate (below): every way of running a program beside what a user gets without asking, on one cig. Takes `--only`, `--runs`, `--cig`, `--known`, `--against`, `--markdown` and `--json`, and none of the other flags above |
| `--settle N` | with `--auto`: runs of `cig run` before the `run` side is timed, each told to wait for the compiler it starts (default 5, the runs a script takes to have itself compiled and to run once on what was kept). After them come as many as the script's runs take to decide between its native code and its bytecode, 100 at the most |
| `--cig <path>` | with `--auto`: the cig the paths run on (default: `cig-runtime` beside this cigcompile, reported as `main`). cig's release, as `cigcompile fetch` keeps it, is known by its pinned sha256 and reported as `release`; any other is `other` |
| `--known <file>` | with `--auto`: the known gaps, instead of `bench/auto.toml` as this cigcompile was built with it |
| `--against <json>` | with `--auto`: an earlier `--auto --json`. A failing line then says what both of its sides were in that run |

A WRONG output fails the run: a side whose program's output differs
from the `.expect` file is marked WRONG, gets no time and gives the run
exit `1`.

The gates are in [benchmarks](BENCHMARKS.md#the-gates): `--against`
exits `1` when a non-noisy benchmark is more than 5% slower than
`main`'s or the set's geometric mean more than 2% (each by a
Mann-Whitney test of the samples), or what a benchmark held of its own
or its allocations more than 10% over (in every round, where several result
files are given for a side), and `--trend` when the set has been
slower five nights in a row. A result file that is not `--json` output is a usage error (`3`),
never a pass.

**The auto gate** (`--auto`, otmof-ops/cig-script#339) asks whether the
way a user gets without asking is the fastest way cig has. It is about
ways to run a script, not about two builds of cig, so every side runs
on one cig. For each program of the set that computes something
(`hello` and the three `startup-*` programs time a start and are left
out unless `--only` names them) it runs five sides, each from a home of
its own. A round runs every side once, the order turned by one each
round and backwards every other round, so that no side always follows
the same one; the first round is thrown away. `--runs` is the most
samples a side gets; a program stops sooner once every side has five
and it has had three seconds a side.

| side | what runs | what it is |
|---|---|---|
| `bytecode` | `cig run --engine vm P` with its module kept and `CIG_NATIVE=0` | a path |
| `warmed` | `cig run P` after `cig cherry warm P` | a path, where there was something to warm |
| `compiled` | the program of `cigcompile build --stage c --runtime <cig>` | a path |
| `run` | `cig run P` after `--settle` runs of it and nothing else, with `cig-cherry` installed | what a user gets |
| `build` | the program of `cigcompile build P`: no flag, and whatever runtime cigcompile finds or fetches | what a user gets |

`cig` is the `cig-runtime` built beside this cigcompile, or `--cig`;
`cig-cherry` is the one beside it, put in the `warmed` side's own cig
home and in the `run` side's (`<home>/.cigscript/bin`, where an
installer puts it and where a run looks for a compiler it may start by
itself). With no `cig-cherry` beside the compiler `warmed` is absent
and `run` runs all the same. Every run's output is held to the
`.expect` file, and a WRONG side fails the run.

**`run` settles until the script has warmed itself.** A script's own
runs have it compiled (cig's `warm` setting, otmof-ops/cig-script#339).
A run that lasts asks for it while it runs, and goes on with the code once
it is there. Any other run asks as it ends, where it finds the kept
profile settled and a function sampled often enough for a question to pay
(four times in a run for a script of up to 75 kB, more for a longer one).
Either starts `cig cherry __warm` in the background, which asks
`cig-cherry --auto` what pays. A user's runs are seconds apart; the
harness's are not, so each settling run has `CIG_WARM=wait` and waits for
the compiler it starts. Five settling runs, the default, are what a script
longer than 4 KiB with short runs takes: the tree-walker; the tree-walker,
which leaves the lowering behind; the VM's first sampled run; the run that
agrees with the kept profile, asks and waits; and one run on what was
kept. A shorter script, and every program of the set is one, is on the VM
from its first run and asks in its second at the latest, so three of its
five are on what was kept. Every timed run, of every side, has
`CIG_WARM=off`: no timed run starts a compiler or is timed by cig itself,
and native code that is kept is used, unless the script's own runs were
slower with it. So has the run that keeps the module for `bytecode` and
`warmed`: nothing but what the side is lies in its home. A cig from before
the setting ignores the variable. With `--settle 1` a script whose run is
short has asked nobody, and the report says what was timed.

**And then until its runs have decided.** cig times a script's runs with
and without the native code they had made, and goes with the faster
(cig-script's decision 0012). A clear winner takes four runs. Otherwise
each run draws which of the two it uses, for 83 runs at the most, and
such a run is neither path. So after the settling runs the side is run on,
the same way, while `cig --json tin` says that its script has not decided
(`timings_open`). The conditions say how many runs each program took. A
script that went back to its bytecode is timed on it, as a user has it.

**Whether `run` warmed itself** is asked of cig, never read from a
time, and said beside each program's `run` (the `warmed itself` column)
and under the table:

| word | what cig said of the side's home |
|---|---|
| `yes` | `cig --json tin` counts native code in the tin before the side's timed runs and after them: the side's home is that program's alone, so it is the script's own |
| `and back` | the same, and `timings_slower` counts the script: its runs were slower with that code, so it was timed on its bytecode |
| `nothing pays` | no native code is kept, and `cig __feedback --kept` says a compiler was handed the kept profile (`judged=`) |
| `FAILED` | the same, and the tin keeps the failure of the process a run started (`native/last-failure`): the line says what failed |
| `no` | no compiler was handed anything: no profile is kept, or one is and none has judged it, with the most samples a run took in one function |
| `CHANGED` | the tin did not count the same before the timed runs and after them: the program is not counted as warmed |
| `-` | this cig does not say (a cig whose `tin` counts no native code), or `run` was not timed |

The conditions count the programs that were timed with native code
their own runs had compiled, and those a compiler found nothing to
compile for.

**What a side runs with.** Its own home; on Unix a `PATH` of
`/usr/bin:/bin`, so no `cig` of the caller's is there for a plain build
to take; and none of the variables that choose an engine, a budget, a
runtime, the code a build makes, or whether a run samples and has its
script compiled (`CIG_ENGINE`, `CIG_NATIVE`, `CIG_PROFILE`, `CIG_WARM`,
`CIG_MAX_STEPS`, `CIG_MAX_ALLOC`, `CIG_AUTO_LOWER`, `CIG_VALIDATE`,
`CIG_INTERNAL_FEEDBACK`, `CIG_KEYS_DIR`, `CIG_UPDATE_MANIFEST`,
`CIGCOMPILE_RUNTIME`, `CIGCOMPILE_BODIES`, `CIGCOMPILE_OFFLINE`): the
caller's `CIG_WARM` reaches no side, and the harness sets its own as
above. So
the user sides run as a user's shell runs them, with three things set
that a user's shell does not have, the same on every side:
`CIG_SEAL_KEY=file` (the tin's key in a file, never the keyring),
`CIG_REPORTS=never` and `CIG_DOCTOR=0`. The paths run with the same
settings. `bytecode` names its engine because a kept module alone does
not make a run the VM's on every cig: on cig 1.25.0 and older a plain
`cig run` is the tree-walker's.

**What is not a path, and what is not judged.**

- A path that cannot be had (no `cig-cherry`, a `warm` that fails, a
  runtime that runs no stage `c` program) is `absent` with its reason,
  never a zero.
- `warmed` where `cig cherry warm` found nothing to warm is `cig run`
  again. It is timed and shown (`no path`), and is not one of the
  paths the best is taken from.
- `build` is judged only where the runtime its program was made from
  is the cig the paths ran on, by its sha256, as the build's own record
  names it. Otherwise it is `other cig`: timed, shown, given no verdict,
  and the report says which cig it was. To measure a cig of your own,
  build it for musl as its release is and put it beside the compiler as
  `cig-runtime`, where a plain build finds it. This repository's own
  `cig-runtime` runs the same code without the allocator and the copy
  routines cig's program file gives a musl build, and is much slower on
  strings. A glibc `cig-runtime` beside the compiler is passed over by a
  plain build, which then fetches cig's release.
- After the `run` side's second settling run and each one after it,
  the harness waits (ten seconds at most) for the lowering that run
  left behind: for both the `.seen` mark and the `.lowering` marker
  beside the modules to go. The engine of every timed run is read from
  cig's own records, and a `run` side whose timed runs were not all on
  one engine says so.

**`cig run` starts later than a compiled program.** It finds the
script's module and its native code in cig's home, which takes a few
tenths of a millisecond for any script, and a program that carries both
doesn't. Beside a program of five milliseconds that's more than the gate is
about. So `loop` is timed in every run, whatever `--only` names: the shortest
program of the set that its own runs have native code made for. What its
`run` takes longer than its compiled program is taken off any other `run`
that is held to `compiled` (the other paths are `cig run` too, and start as
late). The ratio a verdict goes by is without it, the table's cells are with
it, and the report says how much it was. The start itself is held on
`loop`'s own line, by a row of the known gaps like any other, so it can't
grow unseen.

**What decides.** The best path of a program is the lowest median of
its paths.

| a user side is | when |
|---|---|
| `held` | its median, less `cig run`'s later start where that applies, is at most 1.05 of the best's |
| `not significant` | its median is over, and a one-sided Mann-Whitney test at 5% does not find its samples slower than the best's times 1.05. Said, and not a failure |
| `known` | the test finds it slower (a gap), and a row of `bench/auto.toml` covers it within its `most` |
| `OVER` | a gap past its row's `most`, by the same test. Exit `1` |
| `UNEXPLAINED` | a gap no row covers. Exit `1` |
| `noisy, not gated` | a gap that would fail, where the side or the best path has a coefficient of variation over 5% **and** the samples overlap: the side's fastest sample is at or under the limit (1.05, or its row's `most`) times the best path's slowest but one. Without the overlap noise excuses nothing, and one slow run of the best path is no overlap |
| `ABSENT`, `NO PATH` | it was not timed, or no path was. Exit `1` |
| `other cig` | `build`, on another cig than the paths': not judged |

With fewer than five samples on a side the medians decide alone. A run
in which noise excused more than half of the lines that were judged
decided nothing: it says so and exits `4`, and is to be made again on a
quieter machine. A run that could not be made exits `3`, as any usage
error does. A failure exits `1` whatever the noise.

A failing line gives both medians, because a ratio moves when either
side does: a path that gets faster widens every gap held to it. With
`--against <json>` it also says what each was in that earlier run.

**The known gaps**, `bench/auto.toml`:

```toml
[[gap]]
side = "build"          # run, build or first
program = "mandel"      # a program, or "*" for every program
cig = "release"         # optional: main or release
arch = "x86_64"         # optional: x86_64 or aarch64
version = "1.26.0"      # optional: the cig version the cause is true of
stage = "b"             # optional, `build` rows: the stage the build made
most = 7.6              # the largest ratio to the best path it may have
cause = "what makes it slower, and the issue that will change it"
```

- A row counts as used whenever it applies and the side's median is
  over the limit, whatever the test said.
- A program's own row wins over `*`, and a row that names the machine
  or the cig over one that does not.
- A row that applies to the run and names another `version` than the
  run's cig has, or another `stage` than the build made of that
  program, covers nothing and fails the run (`no longer true`): its
  cause has to be looked at again. So a row for cig's release names its
  version, and the next pin turns it into an error and not into a cause
  that is no longer so.
- A row that covered nothing in a run of the whole set is said (`no
  longer needed`; a `first` row only where the run ran its program
  once, since which programs are the shortest is the run's), and a row
  whose `most` is over 1.5 times the widest ratio it covered is said
  (`wider than needed`). Neither fails.
- The file is read strictly: an unknown key, a missing one, a `most`
  under 1.05, a `version` that is not three numbers, a `stage` on a row
  that is not `build`'s, or the same side, program, machine and cig
  twice is a usage error (`3`) before anything runs.

Apart from the five sides, the three shortest programs of the run are
run once: `first`, the first `cig run` ever in an empty home, a fresh
home a sample, is held to `first-vm`, the same with `--engine vm`, at
1.03.

The report is a row a program (each side's median and its ratio to
the best path, the best path's name, the stage the plain build made,
each user side's verdict, whether `run` warmed itself), then the
geometric means over the programs that have every side the run counted,
the causes in full, what was not significant, noisy, no path, not
judged or absent, what `run` was timed with, what the rows came to,
and the conditions: the machine, the cig the paths ran on and the one a
plain build took with their versions and sha256, the stages built, the
settle count and what the settling and the timed runs were told, how
many programs warmed themselves, the variables, and the engine of
`run`'s timed runs. `--markdown` is the table for a job's summary.
`--json` has every sample of every side, each program's `self_warmed`
(`state`, `native`, the entries counted before and after, the
sentence) and `deciding_runs`, the programs by state, and `settling_warm` and
`timed_warm`, with the report on standard error.

`.github/workflows/auto-gate.yml` runs it on x86-64 and aarch64, on a
musl build of this tree: a fast subset on a pull request that changes
more than the docs, the whole set nightly and by hand, and a second
leg on cig's release nightly and on a pull request that changes
`src/digests.rs`. It is a gate: a pull request fails on a gap that
`bench/auto.toml` does not name, on either machine.

## Reading what a program carries

### `cigcompile audit`

Read the hardening a program carries from its headers, which is cig's
build's: a program is cig with a script appended.

- **ELF**: PIE, RELRO (full with BIND_NOW, or static), a stack that is
  not executable, CET (IBT and shadow stack) or AArch64's BTI and PAC.
- **Mach-O**: PIE, the stack, a code signature, each slice of a
  universal binary.
- **PE**: ASLR, NX, Control Flow Guard, an Authenticode signature.

`audit` is a report: the exit is `0` whatever it finds. `--json` gives
each part as a field.

### `cigcompile verify`

Check a program is what a build makes, part by part, and run nothing.
A program in payload format 2 (every program this cigcompile builds) is
read part by part as its file lays them out
([how it works](how-it-works.md#what-a-program-is)):

- **runtime** — the runtime against the sha256 of cig's release assets
  this compiler pins (`--runtime <cig>` holds it to a specific cig
  instead, a cig built from source), and against the `runtime_sha256`
  and `cig` its record gives.
- **record** — the record reads, follows the format's rules and is
  written as a build writes it.
- **section source** — its bytes against the table's sha256, its text
  against the record's `sha256`; with `--script <path>`, against the
  script on disk (a change is named by its first line).
- **section bytecode** (stage `b`) — its bytes against the table, then
  read, verified, and compared with a fresh lowering, at the recorded
  `opt`, of `--script`'s text or, without it, of the `source` section.
  A program another cigcompile or cig built is read and verified, and
  its lowering is `unchecked`.
- **section native** (stage `c`) — its bytes against the table, then
  read, and compared with a fresh compile, at the recorded `opt`, for
  the recorded target and by the recorded `backend`, of `--script`'s text
  or, without it, of the `source` section. Machine code cannot be read as a script can: this is
  the check that a program's native code is what this compiler makes of
  its script, on any system that runs the compiler. A program another
  cigcompile or cig built is read, and its compile is `unchecked`.
- **section `<id>`** — any other section, against the table.
- **section table** — the table's rules: ids, order, encodings, flags,
  versions, and where each body lies.
- **padding** — the zeros between the record, the bodies and the table.
- **trailer** — `CIGPROG2`, its flags, and the payload, record and table
  lengths it gives, against where the runtime's image ends.

The trailer's head sha256 covers the record and the table, so a change
there is told from a change in a body: with the head holding, a body
that does not match is that section; with it broken, an entry that does
not match its body is the table, and otherwise the record. Then the
whole file is held to what a build of those parts writes, and the first
difference is named by the part it falls in.

A program in format 1 (built by cigcompile 0.4 and earlier) keeps its
parts: **runtime**, **payload** (the checked script and its record
against the sha256 its trailer and its record carry), **script** (with
`--script`) and **whole** (the file against what a build of those parts
writes).

The parts that need no program format:

- **signature** — with `--signature <file>`, an SSH signature of the
  program. Without `--allowed-signers` only the signature's integrity
  is checked (`-Y check-novalidate`) and the part is reported
  `unchecked`. With one, the signer must be in the file; `--identity
  <id>` names which signer (the default is `*`).
- **pass** — with `--pass <file>`, a program pass (as `build --pass`
  writes it): it holds here (this machine made it, or a signer trusted
  here for programs did) and it names this program by sha256. Who is
  trusted is `--allowed-signers` when given (a line's namespaces must
  name `cigpass-program`), else cig's own allowed signers; either file
  must be yours, a regular file and closed to others' writes, or it
  trusts nobody. Checking a pass makes no key on a machine that has none.
Each part is `ok`, `DIFFERS` or `unchecked`. The exit is `1` when one
part differs; the first `DIFFERS` is named.

### `cigcompile reduce`

Cut a script down to the smallest one that still shows the problem,
for a bug report. By default, "interesting" means a program built from
it differs from its script (what `cigcompile test` would find); when
the script and its program agree, `reduce` says so. With a command after
`--`, "interesting" means the command exits `0` on the candidate:
`{}` is the candidate's path, else it goes last. Every candidate must
still pass `cig check`.

```
$ cigcompile reduce many.cig -- grep -q "sum" {}
reduced many.cig from 5 lines to 4 in 5 tests: many.reduced.cig
```

`-o` names the output; the default is `<name>.reduced.cig` beside the
input.

## Packaging a release

### `cigcompile package`

Write a Homebrew formula (`--brew`) or a Scoop manifest (`--scoop`)
for a released program, pointing at its release assets by URL and
sha256. Nothing is built: the formula or the manifest installs what the
release already published.

Flags:

| flag | does |
|---|---|
| `--brew` | a Homebrew formula (a Ruby class) |
| `--scoop` | a Scoop manifest (a JSON object) |
| `--manifest FILE` | a JSON manifest of `{name, version, homepage, license, description, assets: [{target, url, sha256}]}` |
| `--name N`, `--version V`, `--homepage URL`, `--license SPDX`, `--description TEXT` | the five fields; override a manifest's if one is given |
| `--asset TARGET=URL,SHA256` | a per-target asset, repeatable; overrides the manifest's for that target |
| `-o PATH` | write to a file instead of stdout |

`--brew` needs macOS or Linux assets; `--scoop` needs Windows ones.

## `cig-cherry`

A second executable of this package, beside `cigcompile`. `cig cherry
warm` starts it; it is not a command to run by hand. cig links no code
generator, so this is how it gets a script's hot code compiled: the
generator stage `c` uses (`crates/cig-codegen`), with a bytecode module
or a script's text going in and a section of machine code coming out.

```
cig-cherry --versions [--file <MARK>]
cig-cherry bodies --arch <x86-64|aarch64> [--backend <cranelift|own>] [--rule <loops|every>] [--profile <N>] [--auto [--running <I,J,...>] [--try <I>]] [--report]
cig-cherry entries --arch <x86-64|aarch64> [--backend <cranelift|own>] [--rule <loops|every>] [--profile <N>] [--auto [--running <I,J,...>] [--try <I>]] [--report]
```

**`--versions`** prints what the executable was built from, a name and
a value a line with one space between them, and exits `0`:

```
cig-cherry 0.6.0
cigscript 1.26.0
lowering 8
level 1
bytecode 3
section 4
interface 12
profile 4
generator cigcompile-0.6.0+cig-codegen-0.6.0+flint
arch x86-64 aarch64
auto 1
running 1
try 1
backend cranelift cigcompile-0.6.0+cig-codegen-0.6.0+cranelift-0.137.3
backend flint cigcompile-0.6.0+cig-codegen-0.6.0+flint
image 4d30fa8dcdde42aea937d9380c50372f08898ab926df4d7dfeffb45c86e1c605
```

`cig-cherry` is this package's version and `cigscript` the cig it was
built against. `lowering`, `level` and `bytecode` are the lowering's
version, its default level and the bytecode format a module must be
of. `section` and `interface` are the `native` section's version and
the version of what machine code and cig's VM share. `profile` is the
format of the profiles `--profile` reads. `generator` is one word for
what makes the code (this package's version, the code generator's, and
which back end, with its own version where it is Cranelift), `arch` lists the machines `--arch` takes, `auto` is the
number of the rule `--auto` answers by (a compiler without the line
has no `--auto`), and `running` and `try` say the same of `--running` and `--try`.
`--try <I>`, with `--auto`, puts the body of function I into the answer whatever
pays, for a run to time it against its bytecode: the body the plan gives where
the plan has one, and the body `--rule every` gives otherwise, with no typed
entry. Everything else in the answer is what it is without it, and an index the
module has no function for is refused with status 3
([decision 0021](decisions/0021-machine-code-no-rule-asked-for.md)). There is a `backend` line for each back end that
makes code for the machine this runs on: its name, as `--backend` takes
it, and the `generator` of what it makes; the `generator` line above
them is of the one that is taken without the option. `image` is the BLAKE3 hash of the executable that
answers, by which cig tells two compilers apart behind one launcher.

`--file <MARK>` names the file that was started, by its mark: its length, the time it was written and
the time it last changed, as `1:2.3:4.5`. Where that is the executable that answers, the line is
`image started`. Whoever started it has the file's bytes and needs no hash of them, and the answer is
there after 2 ms instead of 13. Behind a launcher the line is the hash, as without the option.

**`bodies`** reads one bytecode module, whole, from standard input: the
bytes cig keeps for a script, as a program's `bytecode` section holds
them. It writes one stage `c` section to standard output, as a
program's `native` section is laid out: the body of every function the
rule gives one, in the module's order of functions, no entry and no
site, and the module's hash and the rule in its footer. When no
function gets a body it writes nothing at all.

- `--arch` names the machine the code is for. Either is compiled on
  any machine.
- `--backend` names what makes the machine code: `flint`, cig's own back
  end, which makes it without the option, or `cranelift`. `cig cherry warm
  --backend` hands its name over, and so do cig's setting `backend` and
  `CIG_BACKEND`.
- `--rule loops`, the default, is what a stage `c` build uses: a
  function gets a body when one of its loops is faster as machine
  code. `--rule every` gives every function a body, for tests and
  measurements.
- `--report` adds to standard error a line a function, `fn<i> body
  <bytes>` or `fn<i> none: <why>` (`fn0` is the top level), and then
  `total bodies <n> functions <m> bytes <b>`. Without it a run that
  succeeds writes nothing there.
- A body's line ends with `; made the second way, each variable with a
  register of its own: <what>` where Flint refused the
  function with registers that variables share, and made it once more
  with none shared. The code is right and its loops are slower; the
  refusal is a defect of the back end, and `<what>` is what to report.
- Or with `; made the older way, with no picture of its frame: <what>`.
  That is as right, and slower wherever the function goes. Where `<what>`
  is that it takes too many steps, or how many bytes its frame would have,
  the function is longer than what a body may take. Anything else is a
  defect to report.

With no profile, a body here is, byte for byte, the body `cigcompile
build --stage c` makes of the same module. Bodies are all `bodies`
makes: an entry (a function compiled whole for its argument types) is
compiled from the script, which a module does not carry. The module
is parsed and verified before the generator sees it.

**`entries`** reads one script's text, whole, from standard input, and
writes the section a stage `c` program carries for that text: its
typed entries with their sites, and its bodies after them. When the
script gets neither an entry nor a body it writes nothing at all.

- The text is lowered as `cig run` lowers it: parsed, checked with no
  extra name, and lowered under the file name `""` at the default
  level. So the footer names the hash of the module cig keeps for the
  script, and a cig can hold the answer to that: it takes the section
  only when the footer's module is its own.
- `--arch` and `--rule` are `bodies`' own. A typed entry does not
  depend on the rule.
- `--report` adds to standard error a line for each typed entry,
  `fn<i> entry <argument types> -> <result type>`, a line a body,
  `fn<i> body <bytes>`, a line for each function that gets neither,
  `fn<i> none: <why>`, and then
  `total entries <n> bodies <n> functions <m> bytes <b>`.

With no profile, the code, the entries, the sites and the bodies are,
byte for byte, those of the program `cigcompile build --stage c` makes
of the same text: one function of the generator makes both. Only the
footer's module hash differs, because a program is lowered under its
file's name and a script under `""`.

**`--profile <N>`**, on either command, says that the last N bytes of
standard input are a profile: what earlier runs of the module saw at
its instructions, and what the native code of earlier builds lost, in
the bytes of `cig_native::profile` (what `cig __feedback --profile`
writes, and what `cig cherry warm` hands over of the profile cig keeps
for a script). The bytes before them are what the
command reads without the option: the module for `bodies`, the
script's text for `entries`. N is a count of bytes in decimal digits.

- With a profile, the bodies are compiled with guesses. An arithmetic,
  comparison or index instruction that saw one type an operand gets
  the code for that type behind a test of it, and where the test
  fails the interpreter runs that instruction. An instruction that
  saw more than one type, or that the profile holds no record of, is
  compiled as it is without a profile.
- **A body is for what the runs met.** Where the profile has one kind of
  thing at an instruction, the body leaves with any other and has no
  code for it (decision 0047). `--report` says at how many instructions
  behind the body's size: `fn2 body 412; lean at 7 sites`. The marks
  below end that, a `left` at its place and the others in the whole
  function: the next body takes whatever comes there.
- **A profile also says what earlier builds lost,** and a build is
  made without it (decision 0010, section 5):
  - a pc at which a guess kept leaving (`left`): no register is held on
    a guess across that pc, and what the profile has of the instruction
    there is no guess;
  - a resume point the runtime closed (`closed`): its region is
    compiled with no guess, and nothing that the program's text says of
    the function is taken for granted. The region is the innermost loop that
    holds the pc, or from a pc outside every loop to the end of the
    first loop after it;
  - how many builds of a function lost (`lost`): at two it is compiled
    with no guess and every closed region of it is the interpreter's,
    and at three it gets no body.

  Where that leaves nothing that would run faster as machine code, the
  function gets no body. A mark at a pc that starts no instruction of
  the function is nothing. A profile that says more never gives back a
  guess, a held register or a region that one that says less took.
- `--report` says what a mark took after the function's line, each
  clause behind a semicolon: `fn2 body 412; R3 is held on no guess: a
  guess left at pc 12`, `fn4 body 380; pcs 5 to 19 are compiled for
  whatever comes: the resume point at pc 5 was closed`, `fn5 none: 3 builds of it lost,
  so it gets no body`.
- The profile changes no typed entry and no site. With no mark in it,
  it does not change which functions get a body, and adds a way in
  only at the first instruction of a loop in a body that holds a
  register on a guess.
- The profile is format 2, and is as `cig` hands one over: it does not
  say what was last judged of it, and names no compiler for its marks.
  Those two are `cig`'s own and say nothing of the module, and the
  bytes without them are what the hash in a kept entry is of. A profile
  with one of them is refused, and so is one of another format, with
  both formats in the line.
- The profile must be of the module: for `bodies` the module on
  standard input, for `entries` the module the text lowers to, whose
  hash the footer names.
- Without `--profile`, standard input is read to its end as the module
  or the text, and the answer is byte for byte what it is above.

**`--running <I,J,...>`**, with `--auto`: the script is running while its
code is made, and these are the functions it has a frame of, by their index
in the module, the top level being 0. A function whose every call goes to a
typed entry gets no body, since nothing would enter it. One of these gets one
beside its entry where its loops pay, and a way in at the head of each loop
that is machine code: its frame is in the middle of a loop and makes no call
any more. The answer is a function of this too. An index the module has no
function for is refused with status `3`.

**`--auto`**, on either command and only with `--profile`, compiles
what pays and nothing else. A profile kept from ordinary runs holds how
many samples fell at each `steps` instruction, and so how often each
loop turns in a run. With `--auto` each function the plan would compile
is weighed by that (decision 0010, "What pays"):

- A function is compiled when what its machine code saves a run is
  more than 1.19 times what it costs every run to carry (1.6
  instructions a byte). A function the profile has no sample in saves
  nothing, and no code is made of it.
- The script is warmed when sixteen runs' saving, less what is
  carried, is more than 1.19 times what the warm costs once: this
  process, the code made, and what cig pays to keep the answer.
- What is kept is compiled as without `--auto`: a body is the same
  bytes, and where every function pays the whole answer is. Typed
  entries are linked to one another, so they are made again of the set
  that is kept. An entry that compiled code calls is weighed with its
  caller and goes when its last compiled caller does.
- The answer is always a section. Where nothing pays it has no code,
  no entry and no body, names the module in its footer as any other
  does, and the status is `0`: "nothing pays" is an answer. Whatever
  could not be answered keeps its status and its line below.
- `--report` adds, after its other lines, a line for each function
  weighed and one for the script, in machine instructions a run:
  `fn3 auto saves 12,300,000 carries 8,620: compiled`, `fn5 auto saves
  0 carries 0: left out, the profile has no sample in what would be
  machine code`, `auto saves 12,300,000 carries 179,508 costs
  24,976,088: pays` (or `does not pay`). A script the plan compiles
  nothing of has `auto: the plan names nothing to compile: nothing is
  weighed` in place of that last line. A function left out has `fn5
  none: left out: its machine code does not pay by the profile's
  volume` where its body's line was. The other reasons are `it does
  not save 1.19 times what it carries`, `by the profile it would lose`,
  `it counts no step of its own, and no builtin calls it often`, `what
  calls its typed entry is left out` and `the script's saving does not
  pay for the warm`. The cost of an answer with no code has nothing for
  keeping it.
- It weighs the plan's rule: with `--rule every` it is a usage error,
  as it is without `--profile`.
- A profile measured with a quantum of 0 (one `cig __feedback` wrote)
  has no volume. The answer is the section with nothing in it, and
  standard error says `auto: the profile was measured with a quantum
  of 0 and has no volume: nothing is compiled`, with `--report` and
  without it.
- A function that took fewer than four samples in every run has no
  record in a profile, so it has no volume either.

Either command's answer depends on standard input and the arguments
alone. Neither opens a file (`--versions` reads one, the executable
itself, for its `image` line, where that isn't the file that was started) and neither reads an environment variable
(`CIGCOMPILE_BODIES` is `cigcompile build`'s, and changes nothing
here) and no clock, so the same input gives the same bytes on any
machine. Nothing is written to standard output until the whole answer
exists, so a run that fails leaves nothing there, and says what failed
in one line on standard error.

| code | meaning |
|---|---|
| `0` | done: a section, or nothing where there is nothing to compile; with `--auto` always a section, with no code where nothing pays |
| `1` | standard input could not be read, or standard output could not be written (a reader that has gone gets no line) |
| `2` | a usage error. A `cig-cherry` from before `entries` answers that command with this, which is how cig tells an older compiler |
| `3` | the input was not accepted. A module: standard input is empty, does not parse, has a hash that does not match or another format version, or does not verify. A script: it is not UTF-8, does not parse, does not check, or holds something the lowering does not take. A profile: `--profile` counts more bytes than standard input holds, the bytes do not read as a profile (`--profile 0` never does), or the profile is of another module, which the line says with both hashes |
| `4` | the code generator failed on the input, or the lowering did: a defect |

What it compiles is held to the tree-walker by the differential suite,
which runs every script warmed (`cig cherry warm`, then `cig run`) where
native code loads, on Linux, macOS and Windows:
[how it works](how-it-works.md#the-differential-suite).

## Exit codes

cigcompile shares cig's exit codes for the same things:

| code | meaning |
|---|---|
| `0` | ok |
| `1` | a difference (`test` found one, `verify` found one, `trial` found one, `bench` missed a budget) |
| `2` | a script did not check |
| `3` | a usage error (a flag, a path, a missing runtime, a carton `trial` cannot find) |
| `4` | `bench --auto` decided nothing: noise excused more than half of what it judged |
| `127` | `report` or `trial` found no ciginstaller |

A deeper fault (a panic the thread wrapper catches) exits `70`.

## Error codes

All the codes cigcompile prints end in `cig explain E<code>`, which
has the long version. Compiler-side codes live in `E1000`-`E1012`;
the runtime a compiled program carries meets `E1050`-`E1053` of its
own. [Troubleshooting](troubleshooting.md) is keyed by the exact
message.

**The compiler** (`E1000`-`E1012`):

| code | when |
|---|---|
| `E1000` | nothing to compile: the path holds no `.cig` or `.cigar` script, or it cannot be read |
| `E1001` | no runtime for the target: no cig of the pinned version was found here, and none was fetched |
| `E1002` | the runtime is another cig: a `--runtime` that isn't the version this compiler pins |
| `E1003` | the script's pin is not met: its `# cig` line, or `.cig-version`, asks for a cig the runtime does not satisfy |
| `E1004` | the program cannot be written: a filesystem fault (ENOENT, EACCES, ENOSPC...). The message says which |
| `E1005` | the runtime already carries a program: the file given with `--runtime` ends in a program's trailer |
| `E1006` | an unknown target: `--target` is not one cig is released for |
| `E1007` | two programs would share one name: scripts whose names differ only in case, on a filesystem that does not tell case apart |
| `E1008` | the runtime would tie programs to this machine's libc: the only cig here is dynamically linked, so a program made from it would start only where the same glibc is |
| `E1009` | a script whose name is not printable: the name holds a control or an invisible character, and cig would refuse to run such a program (`E1050`) |
| `E1010` | a script that cannot be a stage b (or c) program: `--stage b` or `--stage c`, and the script holds a construct the lowering to bytecode does not cover (today a `pack` root that runs a pull or a function), or needs an instruction the pinned runtime's VM does not run. The message names it and its line; without `--stage` the build makes stage a |
| `E1011` | a stage c program that cannot be had: `--stage c`, and the target loads no native code (it is built for Linux and macOS on x86-64 and aarch64, and for Windows on x86-64), or the runtime runs no stage c program (a cig says which stages it runs; cig's release has run stage c on Linux since 1.26.0, and the next one runs it on Windows and macOS). Nothing is written. The message names the script and the runtime or the target; the hint names a runtime that runs stage c where one helps, and what a build without `--stage` makes |
| `E1012` | the runtime reads another bytecode: `--stage b` or `--stage c`, and the runtime, a cig of the pinned version, reads another bytecode than this cigcompile writes. It happens to a cigcompile built from its source between two releases of cig, on the release's own cig. Nothing is written; without `--stage` the program is a stage a one |

**A compiled program at runtime** (`E1050`-`E1053`):

| code | when |
|---|---|
| `E1050` | a damaged program: its sha256 does not match the trailer, its record does not read, its trailer is not at its end, a section's bytes do not match the table, or its bytecode does not read, verify or load. A stage b program never runs its source instead |
| `E1051` | a program for another cig: the payload was appended to a cig it was not compiled for |
| `E1052` | not one of the program's run flags: a flag before `--` that cig does not recognize, or an argument that is not valid UTF-8 |
| `E1053` | not this program's run: a run id passed to `--unburn` that was not made by this program |

## Environment variables

- `CIGCOMPILE_RUNTIME` — the path to the cig to append to, when no
  `--runtime` is given. Same precedence rules as `--runtime` (see
  [how it works](how-it-works.md#the-runtime-search)).
- `CIGCOMPILE_OFFLINE` — when set and not `0`, no release is ever
  fetched: a runtime not kept here already exits `E1001`, and the
  message says `CIGCOMPILE_OFFLINE forbids fetching it`.
- `CIG_BACKEND` — what makes the machine code of a stage `c` build, for
  one run: `auto`, `flint` or `cranelift`, as `--backend`, which goes
  before it. cig takes the same variable for what `cig cherry warm`
  compiles. A build does not read cig's own `backend` setting: what a
  program is made with is said where it is built.
- `CIGCOMPILE_DECLARED` — for the compiler's own tests and measurements:
  `0` builds a `.cigar` file without the guesses from what it declares
  (decision 0022). The program is then the one its lowered text alone gives,
  and carries no section `guesses`.
- `CIGCOMPILE_BODIES` — for the compiler's own tests: which functions
  a stage `c` build gives a body. `loops` (what a build makes without
  it): the loops that pay. `none`: entries alone. `every`: a body for
  every function, with machine code for every instruction that has
  any, whether it pays or not; `every-frame` and `every-checked` are
  that with every register kept in the frame, the second also holding
  each type the compiler proved to the register's real value;
  `every-held-late` and `every-held-early` are `every` with a register
  that is lent something holding it as late as it may, and as early;
  `every-asks` is `every` with each store of a list or a map asking
  whether it may have closed a ring, also where the program's text says
  that none comes of it. A program records which it was built with, and
  `cigcompile verify` compiles again with the same.
- `CIGSCRIPT_HOME` — where cig keeps its state. The build index lives
  in `<home>/cache/compile/`, and fetched runtimes under
  `<home>/cigcompile/runtimes/`. Defaults to `~/.cigscript`.
- `NO_COLOR` — never colour (the same effect as `--no-color`).
- `CIG_PLAIN` — plain output without the catchphrases (the same
  effect as `--plain`).

A compiled program also reads cig's own variables when it runs, such
as `CIG_MAX_STEPS` and `CIG_SEAL_KEY`; see cig's documentation.

## The files cigcompile keeps

Under `CIGSCRIPT_HOME` (default `~/.cigscript`):

| path | holds |
|---|---|
| `cache/compile/index.json` | the build index: what each program was built from, so a rebuild that changes nothing touches nothing |
| `cigcompile/runtimes/<version>/<asset>/cig[.exe]` | fetched runtimes, each kept at the sha256 this compiler pins |

Beside each program:

| file | from |
|---|---|
| `<program>.cdx.json` | `--sbom`: the CycloneDX 1.5 SBOM |
| `<program>.sig` | `--sign`: the detached SSH signature |
| `<program>.cdx.json.sig` | `--sbom --sign`: the SBOM's signature |
| `<program>.pass` | `--pass`: the program pass |
| `<program>.oci.tar` | `--emit oci`: the OCI image |
| `<name>_<version>_<arch>.deb` | `--emit deb`: the Debian package |

The build index is a shortcut: lost or damaged, the next build does
the work and writes it again. Fetched runtimes are a cache: they can
be removed, and the next build that needs one fetches it.

## IR and passes

`--emit cir` prints the verified IR ([#3](https://github.com/otmof-ops/cig-compile/issues/3)) instead of a program. The
IR is shaped by `-O` and `--passes`:

- **`-O0`** lowering only. No pass runs.
- **`-O1`** (the default) runs every pass there is in order:
  `fold-consts`, `copy-prop`, `fold-consts`, `sccp`, `dead-pure`.
- **`-O2`** is the same as `-O1` today; the passes still to come are
  what will set it apart.
- **`--passes a,b,...`** runs exactly these passes, in this order,
  for bisecting a bad result.

Every statement opens with a `step` and every loop body with a
`step.iter`: the step budget's ticks, where the interpreter counts
them.

`--emit cir-opt` names the IR after the passes. Today it reads the
same as `cir` at the chosen level; `cir-opt` is reserved so that the
two can split without a flag change.

`--emit bc` lowers that IR to the register bytecode the cig runtime's
VM runs ([#31](https://github.com/otmof-ops/cig-compile/issues/31)), verifies it and prints its disassembly, then each
function's line table (`pc@line:col`). It covers the whole language,
burns (a computed label too), `pack` and chains included, except a
`pack` root that runs a pull or a function: a script that uses one is
refused with the construct and its position (exit 3). It is the module
a stage `b` program carries.

`--passes-diff`, with `--emit`, adds a unified diff of what each pass
changed, or a line saying it changed nothing. `--remarks` says the
same thing in the other direction: one line per change with
`file:line:col`, or a summary a pass. `--json` writes the remarks as
JSON lines.

A stage `b` program's bytecode is lowered at `-O`'s level and the
program records it; a stage `a` program runs its script, so there the
level is recorded and shapes nothing. A program's run is the same at
either level. See [how it works](how-it-works.md#the-ir-and-the-passes)
for the design.

## Stages

A program is the cig this compiler pins with its script appended
(CigScript's `docs/PROGRAMS.md`, payload format 2). Which body runs is
its **stage**:

- **stage `b`** — the program carries the bytecode its script lowers to
  (the `bytecode` section) beside the script (`source`), and cig's VM
  runs the bytecode through the same run as `cig run`: the same kernel,
  burns, plan, journal, rollback, step budget, output and exit codes.
  `--interp` (a run flag) runs the script on the tree-walker instead; a
  damaged bytecode is refused (`E1050`), never run as the script.
- **stage `c`** — a stage `b` program with native code beside its
  bytecode (the `native` section), of two kinds. A **body** is the
  machine code of a function's loops, the top level's included, run on
  the frame cig's VM made for the call; whatever in the loop has no
  machine code the interpreter runs, on that same frame. An **entry**
  is a whole function whose every value is an int, a float, a bool or
  null, compiled for the argument types the script calls it with. The
  VM enters a body at its loops and calls an entry where a call's
  arguments are of its types, and runs the bytecode everywhere else.
  The program does the same thing either way: its output, its errors
  and their positions, where the step budget stops it.
- **stage `a`** — the program carries the script alone, and the
  tree-walker runs it.

Without `--stage`, a build makes the fastest program it can, and the
`compiled` line names the stage it made:

- stage `c`, where the program is for Linux on x86-64 or aarch64, its
  runtime runs stage `c` programs, and something of the script is
  faster as native code;
- else stage `b`, where the script lowers. Stage `b` is faster than
  the tree-walker on every one of the 25 programs it was measured on
  ([BENCHMARKS-2026-11-15.md](BENCHMARKS-2026-11-15.md));
- else stage `a`, with a note that names what did not lower:

```
note: tool.cig is a stage a program: tool.cig:1:1: a `pack` root that runs a pull or a function is not lowered to bytecode
```

A build for a machine that loads no native code, and a build of a
script with nothing to compile, say nothing more: the program is as
fast as this compiler makes it. One case is said, because there is
something to do about it. A script that would get native code, on a
runtime that runs none, is a stage `b` program with a note that names
the runtime and a way to get native code:

```
note: tool.cig is a stage b program: its runtime, cig 1.26.0 at /opt/cig, runs stages a and b, not stage c; for native code, pass cig's release with --runtime (cigcompile fetch --target x86_64-unknown-linux-musl keeps it and prints where it is), or a cig 1.26.0 that runs stage c with --runtime (cig-runtime, built for x86_64-unknown-linux-musl from cigcompile's source, is one)
```

cig's release has run stage `c` on Linux since 1.26.0, so this is said
of a cig of your own, given with `--runtime` or found on this machine.

A cig reads one version of the bytecode, and says which in its own
bytes. A released cigcompile and the cig it pins always agree. A
cigcompile built from its source between two releases of cig may write
bytecode that the release does not read: the version of cig does not
tell, since cig's source has the version of the release before it. On
such a runtime the program is a stage `a` one, which carries the script
and no bytecode, and a note says why and which runtime gives more:

```
note: tool.cig is a stage a program: its runtime, cig 1.26.0 at /home/you/.cigscript/cigcompile/runtimes/1.26.0/linux-x86_64/cig, reads bytecode 2, and this cigcompile writes 3; for a faster one, pass the cig this cigcompile was built with, with --runtime (cig-runtime, built for x86_64-unknown-linux-musl from cigcompile's source, is it)
```

`--stage b` and `--stage c` on such a runtime are refused (`E1012`), and
nothing is written.

`--stage b` asks for the bytecode: the script must lower whole
(only a `pack` root that runs a pull or a function does not, today),
verify, and load in this cig's VM, or the build is refused (`E1010`,
naming the construct and its line):

```
error[E1010 usage]: tool.cig cannot be a stage b program: a `pack` root that runs a pull or a function is not lowered to bytecode
  --> tool.cig:1:1
```

`--stage c` asks for native code, and gets it or an error. Native code
is had when the program is for Linux on x86-64 or aarch64, its runtime
runs stage `c` programs (a cig says which stages it runs), and
something of the script is faster as native code: a loop, or a function
on numbers. The build that writes the program says what got it (one
that finds it up to date says that, and no more):

```
compiled tool.cig -> tool (18.0 MB, cig 1.26.0 for x86_64-unknown-linux-musl, stage c)
  native the top level and 3 functions compiled, 2 left to the bytecode
```

Where the target loads no native code, or the runtime runs none, the
build is refused (`E1011`) and nothing is written. The message names
the script and the runtime or the target, and the hint says how to get
what was asked and what a build without `--stage` makes instead:

```
error[E1011 usage]: tool.cig cannot be a stage c program: its runtime, cig 1.26.0 at /opt/cig, runs stages a and b, not stage c
  = hint: pass cig's release with --runtime (cigcompile fetch --target x86_64-unknown-linux-musl keeps it and prints where it is), or a cig 1.26.0 that runs stage c with --runtime (cig-runtime, built for x86_64-unknown-linux-musl from cigcompile's source, is one), or leave out --stage c for a stage b program, the best this runtime runs
```

```
error[E1011 usage]: tool.cig cannot be a stage c program: native code is built for Linux and macOS on x86-64 and aarch64 and for Windows on x86-64, not for aarch64-pc-windows-msvc
  = hint: leave out --stage c: a build for aarch64-pc-windows-msvc makes a stage b program, the fastest there is for it, or a stage a program from a script that does not lower
```

The second is said before any runtime is fetched. A script that does
not lower is refused as `--stage b` refuses it (`E1010`).

A script with nothing that would run faster as native code is not an
error: the build makes the stage `b` program, which is the same program
without native code, and says why in a note. A folder with such a
script in it builds whole:

```
note: tool.cig is a stage b program: none of its loops would run faster as native code, and none of its functions has native code of its own (`total`: line 4: a list or a map)
```

**What gets native code today.**

- **A loop whose work is arithmetic** on ints, floats and bools:
  counters, sums, comparisons, `for i in a..b`, `while`, in any
  function and at the top level; **reads and writes of a list's
  elements by an int** (`xs[i]`, `xs[i] = v`); **`for x in xs`**,
  whatever the items are; **`xs.push(v)`**; **reads and writes of a
  record's fields** (`b.vx`, `b.vx = v`) where the field holds a
  number; **`math.sqrt`**; and **a check of a value's type by its name**
  (`type_of(x) == "int"`, `type_of(x) != "map"`), which is a compare of
  the value's tag. The loop's native code runs on the
  function's own registers, so it may sit beside anything. What it has
  no machine code for, cig's runtime most often runs one instruction
  at a time without its interpreter's loop (a string, a field that
  holds one, a list or a map made, a builtin that calls no function of
  the script), and the interpreter runs the rest (a `burn`, a call, a
  `try` with a burn inside or with a long `finally`). Any other `try`
  is nothing to run: cig's runtime finds the one that takes an error by
  where that was raised.
- **A function's own code, loops or not**, when there is enough
  arithmetic in it to pay for entering it: a helper a hot loop calls.
  A call inside native code no longer ends it: the runtime makes the
  call and comes back.
- **A function on numbers and bools alone**, with `if`, `while`,
  `for i in a..b` and calls to other such functions, compiled whole for
  the argument types it is called with.

**What stays bytecode, and why.** Native code is a few nanoseconds an
instruction faster than the interpreter, and going from one to the
other costs several times that. A loop that reads a map, builds a
string and adds two numbers each turn would cross over at every
other instruction and run slower than its bytecode, so the compiler
weighs each loop, and each function's code around its loops, and
compiles only what comes out ahead. A
program built at stage `c` is never slower than the same program at
stage `b` by the compiler's own figures, and the runtime bounds what
it can be wrong by: native code whose tests of its operands keep
failing is no longer entered, and the bytecode has the loop back.

`--json` lists the reason for each function without an entry
(`"native": {"compiled": 3, "left": 2, "why": [...], "top": true,
"bodies": 2, "typed": 2, "weighed": 1, "bytes": 5120}`: whether the top
level has a body, how many functions have a body and how many an entry,
how many the compiler weighed and left to the bytecode, and the
native code's length) and carries the note, which it does not print, in
`"warnings"`.

A stage `c` program's native code is machine code, not something a
reader can check as it can the script: `cigcompile verify` compiles the
script again and holds the program's native code to it, byte for byte,
and `CIG_NATIVE=0` runs a program on its bytecode alone
([decision 0006](decisions/0006-native-code-in-a-program.md)).

`--stage a` always makes stage `a`. The record says the stage, the level (`opt`), the target
triple, the runtime's sha256 and, when every argument is the program's,
`own_flags`; a program prints them with `--cig-program`. The same
inputs give the same bytes at every stage, and a build with no
`--stage` writes the same bytes as a build that asks for the stage it
made.
