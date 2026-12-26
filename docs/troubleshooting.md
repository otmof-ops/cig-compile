# Troubleshooting

Every message cigcompile prints ends with what to try next. This page
is the longer version for the ones people meet most, keyed by the
error code the message carries. `cig explain E1001` prints the
canonical page for one of them.

Nothing here is a bug in your script until the compiler says so: every
message starts with the file and the kind of fault.

## Before a build starts

### `E1000 nothing to compile`

```
error[E1000 usage]: no-such-file.cig is not there
  = hint: name a .cig script or a .cigar file, or a folder that holds them: cigcompile build tools/tidy.cig
```

The path is empty, not there, or holds no `.cig` or `.cigar` script at its top
level. Name a `.cig` file, or `cd` into a folder whose top level has
one, or pass a folder with `cigcompile build <folder>`.

### `E1001 no runtime for the target`

```
error[E1001 usage]: no cig 1.26.0 to append the program to was found on this machine
  = hint: found, not usable: its release (cig-v1.26.0-linux-x86_64 is not kept here, and CIGCOMPILE_OFFLINE forbids fetching it); pass cig 1.26.0 with --runtime
```

cigcompile pins exactly one cig version. The runtime for this machine
is the first of:

1. `--runtime`, or `CIGCOMPILE_RUNTIME`;
2. `cig-runtime` beside `cigcompile` (what `cargo build` writes);
3. `cig` on `PATH` or in the humidor, when its version matches;
4. cig's static release, fetched once.

With none of the four, let a build fetch cig's release, or pass a cig
of the pinned version with `--runtime`. `ciginstaller doctor --tools`
shows which of the four this machine would use, and
`ciginstaller update` brings cigcompile and the cig it pins up together.

For another machine, the runtime is always cig's release asset for
it. `CIGCOMPILE_OFFLINE=1` forbids the fetch; `cigcompile fetch
--target <triple>` gets it ahead of time.

### `E1002 the runtime is another cig`

```
error[E1002 usage]: /home/you/old/cig is cig 1.16.1; this cigcompile makes programs for cig 1.26.0
  = hint: pass cig 1.26.0 with --runtime, or use the cigcompile built for cig 1.16.1
```

A cig given with `--runtime` must be the version this compiler pins
(`cigcompile --version` says which). Pass a cig of that version, or
get the cigcompile for the cig you have (`ciginstaller update` moves
both to a tested pair).

### `E1003 the script's pin is not met`

```
error[E1003 usage]: build.cig asks for cig >=1.27.0, and the program would run on cig 1.26.0
  = hint: pinned in build.cig (line 1): build with the cigcompile for that cig, or move the pin once the script works on 1.26.0
```

A `.cig-version`, a `# cig` header, or the manifest's `cig` key asks
for a newer cig than this cigcompile is for. Lower the pin, update
cigcompile to the one that pins the cig the script wants, or move the
pin once the script works on the installed cig.

### `E1004 the program cannot be written`

```
error[E1004 usage]: cannot write bin/hello: Permission denied (os error 13)
  = hint: write it somewhere you can with -o
```

A filesystem fault. The operating-system reason is in the message:
`ENOENT` (name a parent that exists, or a path `-o` creates), `EACCES`
(the folder's permissions, or a read-only mount), `ENOSPC` (free the
space the message names). The build left `--out` as it was.

### `E1005 the runtime already carries a program`

```
error[E1005 usage]: out/old is a compiled program (compiled from script.cig), not cig
  = hint: name cig (not a program) with --runtime
```

A file given with `--runtime` ends in a program's trailer: it was
compiled by another build. Pass cig itself; the runtime is the base,
not the output.

### `E1006 an unknown target`

```
error[E1006 usage]: `rustbsd` is not a target cig is released for
  = hint: cigcompile targets lists them, e.g. --target x86_64-unknown-linux-musl
```

`--target` names a target `cigcompile targets` lists. The listing has
the triples (`x86_64-unknown-linux-musl`) and the short asset names
(`linux-x86_64`); either works.

### `E1007 two programs would share one name`

A folder build whose scripts have names that differ only in case
(`Setup.cig` and `setup.cig`), on a filesystem that does not tell
case apart. Rename one, or move one of them out of the folder.

### `E1008 the runtime would tie programs to this machine's libc`

```
error[E1008 usage]: this machine's cig (/usr/bin/cig) needs glibc 2.39,
  so its programs would not start on most Linux machines
  = hint: cigcompile fetch for cig's static release, or build cigcompile
    with cargo build --release --target x86_64-unknown-linux-musl
```

The only cig here is dynamically linked, so a program made from it
needs the same glibc on every machine that runs it. cigcompile won't
make one: run `cigcompile fetch` (or let the build fetch), or pass a
static cig with `--runtime`. `cigcompile build --runtime <dynamic cig>`
uses one anyway, and warns.

### `E1009 a script whose name is not printable`

```
error[E1009 usage]: script\u{202e}.cig: the script's name holds a control
  or invisible character, and a program prints the name it was compiled from
```

A program carries its script's name and prints it in errors and in
`cig runs`. A name that carries a control (`\n`, `\t`) or an
invisible character (`U+202E`, a zero-width space) could show as
another name on a terminal; cig refuses to run such a program
(`E1050`), so cigcompile refuses to make one. Rename the script to a
name that shows as it is.

### `E1011 a stage c program that cannot be had`

```
error[E1011 usage]: tool.cig cannot be a stage c program: native code is built
  for Linux and macOS on x86-64 and aarch64 and for Windows on x86-64, not for
  aarch64-pc-windows-msvc
  = hint: leave out --stage c: a build for aarch64-pc-windows-msvc makes a
    stage b program, the fastest there is for it, or a stage a program from a
    script that does not lower
```

`--stage c` asks for native code, and the build makes it or stops:
it never hands back a stage `b` program in its place. Nothing was
written, and a program already at `--out` is as it was. There are two
causes, and the message says which.

**The target loads no native code.** Native code is built for Linux and
macOS on x86-64 and aarch64, and for Windows on x86-64; the message names
the target (Windows on ARM, `universal2-apple-darwin`, FreeBSD, 32-bit
ARM). No runtime changes that, and this refusal comes
before any runtime is fetched. Leave out `--stage c`: the build makes
the stage `b` program, which is the fastest there is for that machine.

**The runtime runs no stage `c` program.** A cig says in its own bytes
which stages it runs. cig 1.26.0's release runs all three on Linux and
the first two on Windows and macOS, where the next release is the first
to run stage `c`. On Linux, then, this is a cig of your own, given with
`--runtime` or found on this machine, and the message says which. Pass
cig's release instead
(`cigcompile fetch` keeps it, and prints where it is and what it runs).
Or leave out `--stage c`: the build then makes the stage `b` program,
and says in a note that the runtime is why.

A script with nothing that would run faster as native code is not
this error: `--stage c` builds it as a stage `b` program and says why
in a note.

### `E1012 the runtime reads another bytecode`

```
error[E1012 usage]: tool.cig cannot be a stage b program: its runtime, cig
  1.26.0 at /home/you/.cigscript/cigcompile/runtimes/1.26.0/linux-x86_64/cig,
  reads bytecode 2, and this cigcompile writes 3
  = hint: pass the cig this cigcompile was built with, with --runtime
    (cig-runtime, built for x86_64-unknown-linux-musl from cigcompile's
    source, is it), or leave out --stage b for a stage a program, the one
    this runtime runs
```

You built cigcompile from its source, and cig has changed its bytecode
since its last release. The runtime is that release's: it has the version
this cigcompile asks for, and it cannot read what this cigcompile writes.
Nothing was written.

`cargo build --release --target x86_64-unknown-linux-musl` makes
`cig-runtime` beside `cigcompile`; pass that with `--runtime`, or leave it
beside the compiler, where a build finds it. A released cigcompile never
says this: it pins a released cig, and a test holds the two to one
bytecode.

## While a program runs

A compiled program is cig for its target, so its errors are cig's
errors with a few of its own. These four are the program-side codes
`E1050`-`E1053`:

### `E1050 a damaged program`

The program's bytes don't match the sha256 in its trailer, its record
doesn't read, or its trailer is not at its end. It was cut short,
edited after compilation, or had bytes written after it. A sha256
catches damage, not tampering (programs are unsigned): if you built
it, compile it again (`cigcompile build`); if you downloaded it,
fetch it again. Zero padding, or a Windows certificate table from
signing, is fine after the trailer.

### `E1051 a program for another cig`

The program's payload was appended to a cig it was not compiled for.
This never happens to a build cigcompile wrote: it's what you get
from pasting a payload onto another cig by hand. Compile the script
again with the cigcompile for the cig you want.

### `E1052 not one of the program's run flags`

```
error[E1052]: a compiled program takes the run's flags first and its own arguments after them
```

A flag before `--` that cig does not recognize (a program accepts
the inherited run flags; `./program --help` lists them), a flag that
needs a value, or an argument that is not valid UTF-8. The program's
own arguments go after `--`: `./tool --dry-run -- --tag v2`.

### `E1053 not this program's run`

A `--unburn <id>` passed to a program for a run id that was made by
a different script or by another program. `cig unburn <id>` rolls
back any run; a program's own `--unburn` is its own runs only.

## After a build

### `cigcompile test` says a program differs

A program does what its script does at every stage, so a difference
is a bug in the compiler, in the runtime, or in the kernel cig has
here. `cigcompile build --stage a` makes the program that is the
interpreter with the script inside; if that one agrees with the script
and the default build does not, say so in the report. The
failing script and command go in a bug report: `cigcompile reduce
<script>` cuts it down to the smallest script that still differs
(by default; with a command after `--`, to the smallest that makes
the command exit `0`), and every candidate still passes `cig
check`.

### `cigcompile verify` says `DIFFERS` on `whole`

The program's bytes aren't what a build of these parts writes. The
runtime and payload parts are `ok` on their own, so something was
written into the program after a build: a signing step, a packer,
or an edit by hand. A program and its signature always match on
disk after a `cigcompile build --sign`; if the signature is there
and the program differs, the signature is not for this file.

### `cigcompile verify` says `DIFFERS` on `script`

The payload's sha256 of the script doesn't match the script on
disk. The script changed after the program was compiled — a usual
sign the build is stale. Build again.

### `cigcompile verify --signature` says `DIFFERS` on `signature`

`ssh-keygen -Y verify` reported the signature does not belong to
this program. Either the program was replaced (rebuild) or the
`.sig` was replaced (fetch it again with the program).

### `warning: /usr/bin/cig is dynamically linked`

```
warning: /usr/bin/cig is dynamically linked, so its programs need glibc 2.39 to start
  and will not run on most Linux machines; cig's release for x86_64-unknown-linux-musl
  needs nothing (build without --runtime, or cigcompile fetch first)
```

`--runtime` named a dynamic cig. The build went ahead because you
asked for it by hand; the program will start only where the C
library the warning names is installed. Drop `--runtime`, or run
`cigcompile fetch` once and let the build pick the static release.

## Running offline

```
error[E1001 usage]: cig-v1.26.0-macos-aarch64 is not kept here, and CIGCOMPILE_OFFLINE forbids fetching it
  = hint: pass the cig for aarch64-apple-darwin with --runtime, or fetch it first: cigcompile fetch --target aarch64-apple-darwin
```

`CIGCOMPILE_OFFLINE=1` was set, and the runtime for the target wasn't
kept here already. Either unset it, run `cigcompile fetch` once with
network, or pass the runtime by hand with `--runtime`.

## When cigcompile itself crashes

A bug in cigcompile (a panic, not an error code) is kept for you, not sent. It joins the family's
one queue, cig's ashtray, as a report from `cig-compile`: with `cig` on this machine cigcompile
hands it over (`cig crash submit --origin cig-compile`), the way `cigo` does; without one it
writes the same report into `$CIGSCRIPT_HOME/ashtray` (`~/.cigscript/ashtray`). Nothing leaves
the machine. Every path in it is a shape, and the command line keeps only the words
cigcompile knows.

```text
ciginstaller crash list          # every tool's reports, together
ciginstaller crash show <id>     # exactly what sending it would carry
ciginstaller crash send <id>     # files it in otmof-ops/cig-compile
```

`reports = never` (`ciginstaller config set reports never`, `CIG_REPORTS=never`, or a setting
your organization locks) means nothing is saved at all: cigcompile says so in one line and stops
as it would have.

## Still stuck

Open a [guidance
request](https://github.com/otmof-ops/cig-compile/issues/new?template=guidance-request.yml)
with the command, what it printed, and `cigcompile --version`. If
it looks like a bug, a [bug
report](https://github.com/otmof-ops/cig-compile/issues/new?template=bug-report.yml)
gets it fixed, with a test so it stays fixed. For a `cigcompile
test` difference, the reduced script `cigcompile reduce` wrote
belongs in the report.
