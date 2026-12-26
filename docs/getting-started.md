# Getting started

Ten minutes: install cigcompile, build a program from a one-line script,
run it on a machine with no cig, then build one for another machine and
check what came out.

## 1. Install cigcompile

[ciginstaller](https://github.com/otmof-ops/cig-installer) installs it,
and checks the download against the release's sha256 and attestation
first:

```sh
ciginstaller install pack builder      # cigcompile with the builder's other tools
# or: ciginstaller install carton      # the whole family at one tested version
cigcompile --version
```

No ciginstaller yet? [How to get it today](https://github.com/otmof-ops/cig-installer#install)
is in its README; once it has a release, that page shows its bootstrap
script. To update cigcompile later, run `ciginstaller update`; to remove
it, `ciginstaller uninstall cigcompile`.

cigcompile needs nothing else installed. A build for this machine uses the
`cig` of the pinned version when it's here, and fetches cig's release the
first time it isn't. On Windows and macOS an SSH client is only needed for
`--sign` and `verify --signature`; `--pass` and `verify --pass` need
nothing.

## 2. Build your first program

Any `.cig` script compiles. A one-line script:

```sh
cat > hello.cig <<'EOF'
exhale "hello from a compiled program"
EOF
cigcompile build hello.cig
```

The first build on a machine prints the fetch, once:

```
fetching cig-v1.26.0-linux-x86_64 from otmof-ops/cig-script (sha256 0f0a5a53cdde...)
kept /home/you/.cigscript/cigcompile/runtimes/1.26.0/linux-x86_64/cig (sha256 matches the pin)
compiled hello.cig -> hello (18.0 MB, cig 1.26.0 for x86_64-unknown-linux-musl, stage b)
  sha256 52e998cdb2c173d19fe945de7531aaa01e1acd5dd72fb931665ee73e46a40c21
```

The line names the stage the build made. With no `--stage` that is the
fastest program the build can make: here stage `b`, the script's
bytecode on cig's VM, because one `exhale` has nothing to compile. A
script with a loop of arithmetic or a function on numbers gets stage
`c`, native code, on Linux; [Stages](commands.md#stages) says when, and
when it is stage `a`.

A second `cigcompile build` with nothing changed reads neither the
runtime nor the program, writes nothing, and takes about a
millisecond:

```
up to date: hello (18.0 MB)
  sha256 52e998cdb2c173d19fe945de7531aaa01e1acd5dd72fb931665ee73e46a40c21
```

That's the build index at work; see [how it works](how-it-works.md).

## 3. Run it with nothing installed

```sh
./hello
```

```
hello from a compiled program
```

That program is the whole cig for this machine with the checked script
appended, so it carries its own runtime: there is no `cig` to install for
it to start. `./hello --help` lists the run flags cig gives every
program (`--dry-run`, `--no-rollback`, `--unburn`, and so on), and
`./hello --cig-program` says what it was compiled from:

```
hello  a CigScript program
  compiled from  hello.cig  (sha256 de4c85156932095faef8c6bb02e3d49759b4f41f0a6bb71f41d94396ebcb49e8)
  compiled by    cigcompile 0.6.0
  runs on        cig 1.26.0 (this binary)
  format         2, stage b
  built          opt 1 for x86_64-unknown-linux-musl
  runtime        sha256 0f0a5a53cdde9918e0a56fbe08ae4beb28027ab2c2cccba68b47c4cf0aa99424
  sections
    source           39 bytes         39 decoded  stored   required  sha256 de4c85156932095faef8c6bb02e3d49759b4f41f0a6bb71f41d94396ebcb49e8
    bytecode        241 bytes        241 decoded  stored   required  sha256 21fb2278595dc8b10e70ae1f443f1b1ff4f219db8d5e1309d3aaa4178c3c5b04
```

## 4. Check the program does what the script does

`cigcompile test` builds the program and compares its `--dry-run` with
the script's, step by step: the same plan, the same output, the same
exit. A program runs its script's bytecode, and native code where it
has some, and each is held to the interpreter by cigcompile's own
tests; `test` on your own scripts is a fast assurance that a build
didn't go wrong in between:

```
$ cigcompile test hello.cig
up to date: hello (18.0 MB)
  sha256 52e998cdb2c173d19fe945de7531aaa01e1acd5dd72fb931665ee73e46a40c21
same     hello.cig (dry run: the same plan, output and exit)
```

If any difference turned up, `test` would exit `1` and name the first
line that differed. [Troubleshooting](troubleshooting.md) says what to
try next.

## 5. Build for another machine

`--target` builds for any machine cig is released for, from any
machine. `cigcompile targets` lists them:

```
$ cigcompile targets
x86_64-unknown-linux-musl        linux-x86_64     stage C  flint or cranelift  run on its own runner                        this machine; runtime /home/you/.cigscript/cigcompile/runtimes/1.26.0/linux-x86_64/cig
aarch64-unknown-linux-musl       linux-aarch64    stage C  flint or cranelift  run on its own runner
armv7-unknown-linux-musleabihf   linux-arm        stage B                      built, not run
aarch64-apple-darwin             macos-aarch64    stage B  flint or cranelift  run on its own runner  no box (E777, E763)
x86_64-apple-darwin              macos-x86_64     stage B  flint or cranelift  run on its own runner  no box (E777, E763)
universal2-apple-darwin          macos-universal  stage B                      run on both Macs       no box (E777, E763)
x86_64-pc-windows-msvc           windows-x86_64   stage B  flint or cranelift  run on its own runner  no box (E777, E763)
aarch64-pc-windows-msvc          windows-aarch64  stage B                      run on its own runner  no box (E777, E763)
x86_64-unknown-freebsd           freebsd-x86_64   stage B                      built, not run         no box (E777, E763)
```

Each row says the best stage a build with no `--stage` makes there,
what can make its machine code (`--backend`; the first is taken), how CI
proves its programs, and what a program there lacks (the box is
Linux's). To build a hello for Apple Silicon:

```
$ cigcompile build hello.cig -o bin-mac/hello --target aarch64-apple-darwin
fetching cig-v1.26.0-macos-aarch64 from otmof-ops/cig-script (sha256 49287cdec5a3...)
kept /home/you/.cigscript/cigcompile/runtimes/1.26.0/macos-aarch64/cig (sha256 matches the pin)
compiled hello.cig -> bin-mac/hello (11.5 MB, cig 1.26.0 for aarch64-apple-darwin, stage b)
  sha256 f32187523ec8f1949cd013c6a44a323e66327e92c0819c6979a91dd4432c4652
```

The runtime for another machine is cig's own release asset for it, of
the version this cigcompile pins; it is accepted only at the sha256
this compiler was built knowing (`src/digests.rs`). A tampered release
would not match, and `CIGCOMPILE_OFFLINE=1` forbids the fetch
altogether.

`cigcompile fetch --all` fetches every machine's runtime ahead of
time, for a build that will run offline later.

## 6. Verify what came out

`cigcompile verify` checks a program is what a build makes, part by
part, and runs nothing: the runtime against cig's release pin, the
record, each section against the sha256 the section table carries for
it, and the padding and the trailer against what a build writes.

```
$ cigcompile verify hello --script hello.cig
hello
  runtime          ok        cig's release asset cig-v1.26.0-linux-x86_64 (sha256 0f0a5a53cdde9918)
  record           ok        hello: hello.cig for cig 1.26.0, built by cigcompile 0.6.0, stage b, -O1, x86_64-unknown-linux-musl
  section source   ok        hello.cig is the script it was built from (1 lines, sha256 de4c85156932095f)
  section bytecode ok        241 bytes, verifies, and is what hello.cig lowers to at -O1
  section table    ok        2 sections: source, bytecode
  padding          ok        zeros, as the alignment needs
  trailer          ok        CIGPROG2, the head sha256 holds
```

Each part is `ok`, `DIFFERS` or `unchecked`. Any `DIFFERS` and the exit
is `1`; the first part that differs is named. See
[shipping a program](shipping.md) for signatures,
[commands](commands.md) for the full surface, and
[how it works](how-it-works.md) for what each part is.

## Next

- [Commands](commands.md): every flag, every exit code, every error.
- [Shipping a program](shipping.md): signatures, SBOMs, the hardening
  report, and the packages cigcompile can write.
- [Troubleshooting](troubleshooting.md): keyed by the error code a
  message prints.
