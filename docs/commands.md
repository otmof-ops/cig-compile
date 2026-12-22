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
cigcompile bench [script] [--set DIR] [--only NAMES] [--runs N] [--ref] [--markdown] [--runtime cig] [--budgets] [--orchestrate SCRIPT] [--alloc RUNTIME] [--against JSON]... [--current JSON]...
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
  CigScript; `--sbom` names the file as written, by sha256.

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
x86_64-unknown-linux-musl        linux-x86_64     stage B  run on its own runner                        this machine; runtime /home/you/.cigscript/cigcompile/runtimes/1.25.0/linux-x86_64/cig
aarch64-unknown-linux-musl       linux-aarch64    stage B  run on its own runner
armv7-unknown-linux-musleabihf   linux-arm        stage B  built, not run
aarch64-apple-darwin             macos-aarch64    stage B  run on its own runner  no box (E777, E763)
...
```

The columns: the target triple, the release-asset short name, the
best stage a build with no `--stage` makes there, how CI proves its
programs (run on its own runner, run on both Macs for universal2, or
built and not run where there is no runner), and what a program there
lacks (`no box` on every target that isn't Linux; see [how it
works](how-it-works.md#the-box-is-linuxs)).

The stage is `C` where a program loads native code (Linux on x86-64
and aarch64) and its runtime runs stage `c` programs, and `B`
everywhere else. For this machine the runtime is the one a build here
would use; for every other machine, and for this one when a build
would fetch, it is cig's release of the pinned version. cig 1.25.0's
release runs stages `a` and `b`, so the table above says `B` on every
row; a runtime found here that runs stage `c` makes this machine's row
say `C`.

`--json` prints the same as objects, with the stage as a build's own
`--json` says it (`"stage": "b"`).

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
x86_64-unknown-linux-musl        /home/you/.cigscript/cigcompile/runtimes/1.25.0/linux-x86_64/cig  runs stages a and b
```

`--json` carries them as `"stages": "ab"`. A runtime that does not run
stage `c` makes stage `b` programs at best: see [stages](#stages).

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
| `--alloc <runtime>` | allocation counts: one interpreted run of each benchmark under a runtime built with `--features alloc-count`, as an `allocs` column (a runtime that does not count gives a dash, never a zero) |
| `--against <json>` | the regression gate: compare with a result saved from `main` by `--json`; repeat the flag to pool interleaved rounds. Exit `1` when it trips (below) |
| `--current <json>` | with `--against`: this pull request's saved results instead of a run; nothing is run |
| `--trend <dir>` | the nightly trend gate over a folder of dated `--json` files; exit `1` after five slower nights in a row. Nothing is run |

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
  read, and compared with a fresh compile, at the recorded `opt` and for
  the recorded target, of `--script`'s text or, without it, of the
  `source` section. Machine code cannot be read as a script can: this is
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
cig-cherry --versions
cig-cherry bodies --arch <x86-64|aarch64> [--rule <loops|every>] [--profile <N>] [--report]
cig-cherry entries --arch <x86-64|aarch64> [--rule <loops|every>] [--profile <N>] [--report]
```

**`--versions`** prints what the executable was built from, a name and
a value a line with one space between them, and exits `0`:

```
cig-cherry 0.5.1
cigscript 1.25.0
lowering 1
level 1
bytecode 2
section 2
interface 2
generator cigcompile-0.5.1+cig-codegen-0.2.0+cranelift-0.137.3
arch x86-64 aarch64
```

`cig-cherry` is this package's version and `cigscript` the cig it was
built against. `lowering`, `level` and `bytecode` are the lowering's
version, its default level and the bytecode format a module must be
of. `section` and `interface` are the `native` section's version and
the version of what machine code and cig's VM share. `generator` is
one word for what makes the code (this package's version, the code
generator's and Cranelift's), and `arch` lists the machines `--arch`
takes.

**`bodies`** reads one bytecode module, whole, from standard input: the
bytes cig keeps for a script, as a program's `bytecode` section holds
them. It writes one stage `c` section to standard output, as a
program's `native` section is laid out: the body of every function the
rule gives one, in the module's order of functions, no entry and no
site, and the module's hash and the rule in its footer. When no
function gets a body it writes nothing at all.

- `--arch` names the machine the code is for. Either is compiled on
  any machine.
- `--rule loops`, the default, is what a stage `c` build uses: a
  function gets a body when one of its loops is faster as machine
  code. `--rule every` gives every function a body, for tests and
  measurements.
- `--report` adds to standard error a line a function, `fn<i> body
  <bytes>` or `fn<i> none: <why>` (`fn0` is the top level), and then
  `total bodies <n> functions <m> bytes <b>`. Without it a run that
  succeeds writes nothing there.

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
its instructions, in the bytes of `cig_native::profile` (what
`cig __feedback --profile` writes). The bytes before them are what the
command reads without the option: the module for `bodies`, the
script's text for `entries`. N is a count of bytes in decimal digits.

- With a profile, the bodies are compiled with guesses. An arithmetic,
  comparison or index instruction that saw one type an operand gets
  the code for that type behind a test of it, and where the test
  fails the interpreter runs that instruction. An instruction that
  saw more than one type, or that the profile holds no record of, is
  compiled as it is without a profile.
- The profile changes no typed entry and no site, and not which
  functions get a body or where a body is entered.
- The profile must be of the module: for `bodies` the module on
  standard input, for `entries` the module the text lowers to, whose
  hash the footer names.
- Without `--profile`, standard input is read to its end as the module
  or the text, and the answer is byte for byte what it is above.

Either command's answer depends on standard input and the arguments
alone. The executable opens no file and reads no environment variable
(`CIGCOMPILE_BODIES` is `cigcompile build`'s, and changes nothing
here) and no clock, so the same input gives the same bytes on any
machine. Nothing is written to standard output until the whole answer
exists, so a run that fails leaves nothing there, and says what failed
in one line on standard error.

| code | meaning |
|---|---|
| `0` | done: a section, or nothing where there is nothing to compile |
| `1` | standard input could not be read, or standard output could not be written (a reader that has gone gets no line) |
| `2` | a usage error. A `cig-cherry` from before `entries` answers that command with this, which is how cig tells an older compiler |
| `3` | the input was not accepted. A module: standard input is empty, does not parse, has a hash that does not match or another format version, or does not verify. A script: it is not UTF-8, does not parse, does not check, or holds something the lowering does not take. A profile: `--profile` counts more bytes than standard input holds, the bytes do not read as a profile (`--profile 0` never does), or the profile is of another module, which the line says with both hashes |
| `4` | the code generator failed on the input, or the lowering did: a defect |

What it compiles is held to the tree-walker by the differential suite,
which runs every script warmed (`cig cherry warm`, then `cig run`) where
native code loads: [how it works](how-it-works.md#the-differential-suite).

## Exit codes

cigcompile shares cig's exit codes for the same things:

| code | meaning |
|---|---|
| `0` | ok |
| `1` | a difference (`test` found one, `verify` found one, `trial` found one, `bench` missed a budget) |
| `2` | a script did not check |
| `3` | a usage error (a flag, a path, a missing runtime, a carton `trial` cannot find) |
| `127` | `report` or `trial` found no ciginstaller |

A deeper fault (a panic the thread wrapper catches) exits `70`.

## Error codes

All the codes cigcompile prints end in `cig explain E<code>`, which
has the long version. Compiler-side codes live in `E1000`-`E1011`;
the runtime a compiled program carries meets `E1050`-`E1053` of its
own. [Troubleshooting](troubleshooting.md) is keyed by the exact
message.

**The compiler** (`E1000`-`E1011`):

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
| `E1011` | a stage c program that cannot be had: `--stage c`, and the target loads no native code (it is built for Linux on x86-64 and aarch64), or the runtime runs no stage c program (a cig says which stages it runs; cig 1.25.0's release runs `a` and `b`). Nothing is written. The message names the script and the runtime or the target; the hint names a runtime that runs stage c where one helps, and what a build without `--stage` makes |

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
- `CIGCOMPILE_BODIES` — for the compiler's own tests: which functions
  a stage `c` build gives a body. `loops` (what a build makes without
  it): the loops that pay. `none`: entries alone. `every`: a body for
  every function, with machine code for every instruction that has
  any, whether it pays or not; `every-frame` and `every-checked` are
  that with every register kept in the frame, the second also holding
  each type the compiler proved to the register's real value. A
  program records which it was built with, and `cigcompile verify`
  compiles again with the same.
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
note: tool.cig is a stage b program: its runtime, cig 1.25.0 at /home/you/.cigscript/cigcompile/runtimes/1.25.0/linux-x86_64/cig, runs stages a and b, not stage c; for native code, pass a cig 1.25.0 that runs stage c with --runtime (cig-runtime, built for x86_64-unknown-linux-musl from cigcompile's source, is one)
```

cig 1.25.0's release is such a runtime, so that is what a build with no
flag says today wherever it uses the release, for a script with a loop
of arithmetic or a function on numbers.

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
compiled tool.cig -> tool (17.0 MB, cig 1.25.0 for x86_64-unknown-linux-musl, stage c)
  native the top level and 3 functions compiled, 2 left to the bytecode
```

Where the target loads no native code, or the runtime runs none, the
build is refused (`E1011`) and nothing is written. The message names
the script and the runtime or the target, and the hint says how to get
what was asked and what a build without `--stage` makes instead:

```
error[E1011 usage]: tool.cig cannot be a stage c program: its runtime, cig 1.25.0 at /home/you/.cigscript/cigcompile/runtimes/1.25.0/linux-x86_64/cig, runs stages a and b, not stage c
  = hint: pass a cig 1.25.0 that runs stage c with --runtime (cig-runtime, built for x86_64-unknown-linux-musl from cigcompile's source, is one), or leave out --stage c for a stage b program, the best this runtime runs
```

```
error[E1011 usage]: tool.cig cannot be a stage c program: native code is built for Linux on x86-64 and aarch64, not for aarch64-apple-darwin
  = hint: leave out --stage c: a build for aarch64-apple-darwin makes a stage b program, the fastest there is for it, or a stage a program from a script that does not lower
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
  number; and **`math.sqrt`**. The loop's native code runs on the
  function's own registers, so it may sit beside anything. What it has
  no machine code for, cig's runtime most often runs one instruction
  at a time without its interpreter's loop (a string, a field that
  holds one, a list or a map made, a builtin that calls no function of
  the script), and the interpreter runs the rest (a `try`, a `burn`, a
  call).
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
