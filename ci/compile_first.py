#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
"""Links cig-cherry or cigcompile to see what a compile comes to, and again with that side by side.

    compile_first.py ARGUMENT...

It stands between rustc and the C compiler that links: COMPILE_FIRST_CC names that one (`cc`), and build-release.py puts
this there (decision 0051). Every other program is linked once, as it was.

A system brings a program into memory by pieces of 64 KB around what it touches. A compile comes to some 1,700 of
cig-cherry's 16,000 functions. They are 3.6 MB, and lay in 107 pieces: 6.7 MB of every first run of a script. So the
first link is run, over scripts of this repository, with a breakpoint on every function, and the second has those
functions in front, the ones first that most of the scripts come to. The third has the constants in front that the
second reads. cig's release has what a start of it runs in front in the same way (its decision 0014), and this is its
script: CIG_SOURCE is the folder of cig's source, and scripts/start_first.py in it does the work.

COMPILE_FIRST_RUNTIME is the runtime that cigcompile puts a program together with.
"""

import os
import pathlib
import shutil
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, os.path.join(os.environ.get("CIG_SOURCE", ""), "scripts"))

# What is compiled to see it: short scripts and long ones, with most of what the language has.
SCRIPTS = ["bench", "docs/research/data/plan-costs"]

# In how many pieces of 64 KB the code that a compile runs may lie in the end. It is 56 for cig-cherry and 62 for
# cigcompile, which lay in 107 and 131. Far above that the linker did not take the order.
PIECES = 85


def scripts():
    found = [path for folder in SCRIPTS for path in sorted((ROOT / folder).rglob("*.cig"))]
    if len(found) < 40:
        sys.exit(f"compile_first: {len(found)} scripts in {', '.join(SCRIPTS)}: say in this file where they are now")
    return found


class Compiles:
    """Compiles by the program at `path`, in a home of their own, and the functions of it that they come to. cig-cherry
    lies beside a cig there, which starts it in the first run of a script and asks it as anybody's does, with a profile of
    what the run did until then. cigcompile makes a program."""

    def __init__(self, name, path):
        import start_first

        self.first, self.name, self.home = start_first, name, pathlib.Path(tempfile.mkdtemp(prefix="compile-first-"))
        self.cig = self.home / "bin" / "cig"
        self.cig.parent.mkdir()
        shutil.copy2(os.environ["COMPILE_FIRST_RUNTIME"], self.cig)
        shutil.copy2(path, self.cig.with_name(name))
        self.program = start_first.Program(self.cig.with_name(name))
        if not self.program.names:
            start_first.fail(f"{path} has no names of functions: something took its symbols")

    def __enter__(self):
        return self

    def __exit__(self, *_):
        shutil.rmtree(self.home, ignore_errors=True)

    def of(self, script):
        kept = self.home / "kept"
        shutil.rmtree(kept, ignore_errors=True)
        env = {"HOME": str(self.home), "TMPDIR": str(self.home), "CIGSCRIPT_HOME": str(kept), "CIG_SEAL_KEY": "file"}
        env["PATH"] = os.environ.get("PATH", "/usr/bin:/bin")
        if self.name == "cig-cherry":
            args, by = ["run", script], self.cig
        else:
            args, by = ["build", script, "-o", self.home / "made", "--runtime", self.cig], None
        # A script that ends with an error was compiled as well, and a refusal comes to the front half of a compile.
        met, ended = self.program.first_come(args, self.home, env, by)
        if ended is None or ended < 0:
            self.first.fail(f"{self.name}: {' '.join(map(str, args))} ended with {ended}")
        return met


def compiles_of(name):
    """What `start_first.link_in_order` asks: which functions compiles by the program at `path` come to."""

    def watched(path):
        with Compiles(name, path) as compiles:
            # A script that's over before a compiler would have been worth it starts none.
            runs = [met for met in map(compiles.of, scripts()) if met]
            if len(runs) < 20:
                compiles.first.fail(f"{len(runs)} scripts came to {name}: nothing to go by")
            order = compiles.first.most_first(runs)
            # And what the training never ran of those functions: another script may come to it.
            return compiles.program, order + compiles.first.halves(compiles.program, order)

    return watched


def together(name, path):
    """In how many pieces of 64 KB the functions lie that a compile of the longest script comes to, how many they are, and
    how large."""
    with Compiles(name, path) as compiles:
        longest = max(scripts(), key=lambda script: script.stat().st_size)
        return compiles.first.pieces(compiles.program, compiles.of(longest))


def main(args):
    if "-o" not in args:
        sys.exit(__doc__)
    import start_first

    cc, out = os.environ.get("COMPILE_FIRST_CC", "cc"), pathlib.Path(args[args.index("-o") + 1]).name
    for name in ("cig-cherry", "cigcompile"):
        # cargo gives it a hash behind its name: `cig_cherry-0123456789abcdef`.
        if out.replace("_", "-").startswith(f"{name}-"):
            return start_first.link_in_order(cc, args, compiles_of(name))
    os.execvp(cc, [cc, *args])


if __name__ == "__main__":
    main(sys.argv[1:])
