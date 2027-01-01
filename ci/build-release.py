#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
"""Build cigcompile and cig-cherry as a release is built: from a profile of what they do (decision 0051).

    python3 ci/build-release.py TARGET

It leaves target/TARGET/release/{cigcompile,cig-cherry}, where `cargo build --release --target TARGET` leaves its own.
In between it

1. builds the two with counters, and a runtime for the programs they make, in target/counting;
2. trains them: they compile every script of the repository, for both processors, by the plan's rule and with a body
   for every function;
3. builds them again from those counts, and links them with the functions that a compile comes to side by side
   (ci/compile_first.py);
4. holds the result to a compiler that has none of it: the same scripts give the same machine code;
5. where they were linked so, packs the names of their functions (cig's scripts/pack_names.py) and then the code that
   no run of the training came to (its scripts/pack_cold.py), asks the packed compiler everything once more, and has both
   crash, to see that a report names the function it happened in and nothing is said beside it.

TARGET has to be one that this machine can run. It needs the toolchain's `llvm-tools` component, and adds it with rustup
where it is missing. A target that can't be built from a profile (PLAIN) is built without one. cig is built so since its
decision 0014, and this follows its scripts/build-release.py.
"""

import concurrent.futures
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
BINS = ["cigcompile", "cig-cherry"]

# What it is trained on: every script of these folders. Those that don't compile count as well: a refusal is work.
TRAINING = ["bench", "docs/research/data/plan-costs", "tests/corpus"]

# How each is compiled: for which processor, and by which rule.
WAYS = [("x86-64", []), ("aarch64", []), ("x86-64", ["--rule", "every"]), ("aarch64", ["--rule", "every"])]

# Targets that rustc links at a fixed address, though their code may lie anywhere: ci/static-pie.sh links these.
FIXED = ["aarch64-unknown-linux-musl"]

# Targets whose linker is told what a compile comes to: ci/compile_first.py runs the program to see it, which takes one
# that this machine can run, and a linker that reads a script. There the blocks that the training never ran go into
# sections of their own as well. Without the second flag LLVM goes by a percentile of all counts, and splits off what
# each compile runs once, since that's nothing beside an inner loop.
IN_ORDER = ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"]
SPLIT = ["-Cllvm-args=-enable-split-machine-functions", "-Cllvm-args=-mfs-psi-cutoff=0"]

# Built without a profile, and why. Try each again when rust-toolchain.toml moves.
PLAIN = {
    "aarch64-pc-windows-msvc": "llvm-profdata refuses what is counted there: the linker puts zeros before the names of "
    "the functions, and it reads them as a name that is empty (Rust 1.99.1)",
}


def say(text):
    print(f"build-release: {text}", flush=True)


def fail(text):
    sys.exit(f"build-release: {text}")


def source_of_cig():
    """The folder of cig's source that this repository pins, where cargo has it."""
    args = ["cargo", "metadata", "--format-version", "1", "--locked"]
    packages = json.loads(subprocess.run(args, cwd=ROOT, check=True, capture_output=True, text=True).stdout)["packages"]
    return pathlib.Path(next(p["manifest_path"] for p in packages if p["name"] == "cigscript")).parent


def build(target, folder, flags, bins, runtime=None, idle=None):
    """The programs `bins` for `target`, with rustc's `flags` beside the ones of .cargo/config.toml, by name. With a
    `runtime` they lie as a compile comes to them, where the target can have that, and what the file `idle` names lies
    apart from it."""
    env = {k: v for k, v in os.environ.items() if k not in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")}
    # The C in them neither counts nor is built from the counts. Where the C compiler is a clang, its build hands it
    # rustc's profile flags, and Apple's counts in an older layout: two layouts in one program end in a crash.
    if "msvc" not in target:
        name = f"CFLAGS_{target.replace('-', '_')}"
        env[name] = f"{env.get(name, '')} -fno-profile-generate -fno-profile-use".strip()
    if target in FIXED:
        name = f"CARGO_TARGET_{target.replace('-', '_').upper()}_LINKER"
        env.setdefault("CIG_STATIC_PIE_CC", env.get(name, "cc"))
        env[name] = str(ROOT / "ci" / "static-pie.sh")
    if runtime and target in IN_ORDER:
        name = f"CARGO_TARGET_{target.replace('-', '_').upper()}_LINKER"
        env |= {"COMPILE_FIRST_CC": env.get(name, "cc"), "COMPILE_FIRST_RUNTIME": str(runtime), "CIG_SOURCE": str(source_of_cig())}
        env["START_FIRST_IDLE"] = str(idle)
        env[name] = str(ROOT / "ci" / "compile_first.py")
    start = time.time()
    subprocess.run(
        ["cargo", "build", "--release", "--locked", "--target", target, "--target-dir", str(folder)]
        + [word for name in bins for word in ("--bin", name)]
        + ["--config", f"target.{target}.rustflags={json.dumps(flags)}"],
        cwd=ROOT,
        env=env,
        check=True,
    )
    say(f"built {' and '.join(bins)} in {time.time() - start:.0f} s")
    end = ".exe" if "windows" in target else ""
    return {name: folder / target / "release" / (name + end) for name in bins}


def scripts():
    """The training set."""
    found = [path for folder in TRAINING for path in sorted((ROOT / folder).rglob("*.cig"))]
    if len(found) < 100:
        fail(f"{len(found)} scripts in {', '.join(TRAINING)}: say in this file where they are now")
    return found


def environment(**more):
    kept = {k: v for k, v in os.environ.items() if not k.startswith(("CIG", "LLVM_PROFILE"))}
    return {**kept, "NO_COLOR": "1", **more}


def compiled(cherry, path, arch, rule, **env):
    """What cig-cherry says to a script: its exit status and its answer."""
    with open(path, "rb") as text:
        ran = subprocess.run(
            [str(cherry), "entries", "--arch", arch, *rule], stdin=text, capture_output=True, timeout=600, env=environment(**env)
        )
    # A script that isn't taken ends with 3. A signal, a fault or a failure of the generator is another thing.
    if ran.returncode not in (0, 3):
        said = ran.stderr.decode(errors="replace").strip()[-600:]
        fail(f"cig-cherry ended with {ran.returncode} on {path.name} for {arch} {' '.join(rule)}: {said}")
    return ran.returncode, ran.stdout


class Counts:
    """What the training counted: a file for each run, gathered into one profile a few at a time."""

    AT_ONCE = 64

    def __init__(self, tool, folder):
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir(parents=True)
        self.tool, self.folder, self.whole, self.runs = tool, folder, folder / "whole.profdata", 0

    def of(self, jobs):
        """Runs `jobs`, functions that take the file their counts go to."""
        for first in range(0, len(jobs), self.AT_ONCE):
            some = [(job, self.folder / f"{first + n}.profraw") for n, job in enumerate(jobs[first : first + self.AT_ONCE])]
            with concurrent.futures.ThreadPoolExecutor(os.cpu_count() or 1) as pool:
                for done in [pool.submit(job, str(own)) for job, own in some]:
                    done.result()
            files = [own for _, own in some]
            for own in files:
                if not own.exists():
                    fail(f"a run left no counts ({own.name})")
            before, after = [self.whole] if self.whole.exists() else [], self.folder / "next.profdata"
            subprocess.run([self.tool, "merge", "-o", after, *before, *files], check=True)
            os.replace(after, self.whole)
            for own in files:
                own.unlink()
            self.runs += len(files)

    def idle(self, pack_cold):
        """A file with the names of the functions that no run of the training came to, which may be packed."""
        names = self.folder / "idle.txt"
        names.write_text("\n".join(pack_cold.idle(self.tool, self.whole, None)) + "\n", encoding="utf-8")
        return names


def train(made, counts):
    start, all_of_them = time.time(), scripts()
    jobs = [
        lambda own, path=path, arch=arch, rule=rule: compiled(made["cig-cherry"], path, arch, rule, LLVM_PROFILE_FILE=own)
        for path in all_of_them
        for arch, rule in WAYS
    ]
    counts.of(jobs)
    # And whole programs, as `cigcompile build` makes them: the runtime is copied and the parts are put together.
    with tempfile.TemporaryDirectory(prefix="cigcompile-build-") as home:

        def program(own, path, n):
            args = [made["cigcompile"], "build", path, "-o", pathlib.Path(home, f"{n}.out"), "--runtime", made["cig-runtime"]]
            env = environment(LLVM_PROFILE_FILE=own, HOME=home, USERPROFILE=home, CIG_SEAL_KEY="file")
            subprocess.run([str(a) for a in args], cwd=home, stdin=subprocess.DEVNULL, capture_output=True, timeout=600, env=env)

        some = [path for path in all_of_them if path.parent.name == "bench"]
        counts.of([lambda own, path=path, n=n: program(own, path, n) for n, path in enumerate(some)])
    say(f"trained on {len(all_of_them)} scripts, {counts.runs} runs, in {time.time() - start:.0f} s")


def check(new, old):
    """The trained compiler says to every script what the counting one said, byte for byte."""
    work = [(path, arch, rule) for path in scripts() for arch, rule in WAYS]
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count() or 1) as pool:
        theirs = pool.map(lambda job: compiled(old, *job, LLVM_PROFILE_FILE=os.devnull), work)
        ours = pool.map(lambda job: compiled(new, *job), work)
        whole = hashlib.sha256()
        for (path, arch, rule), ours_, theirs_ in zip(work, ours, theirs):
            if ours_ != theirs_:
                fail(f"{path.name} for {arch} {' '.join(rule)} is other machine code from the trained compiler")
            whole.update(ours_[1])
    say(f"{len(work)} answers are the same as without a profile, sha256 {whole.hexdigest()[:16]}")


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    target, folder = sys.argv[1], pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    if target in PLAIN:
        say(f"no profile for {target}: {PLAIN[target]}")
        return build(target, folder, [], BINS)
    sys.path.insert(0, str(source_of_cig() / "scripts"))
    import pack_cold
    import pack_names

    counts = Counts(pack_names.tool("llvm-profdata", ROOT), folder / "counting" / "counts")
    # Each run is told where its counts go. The folder is for one that is not.
    generate = f"-Cprofile-generate={counts.folder.as_posix()}"
    counting = build(target, folder / "counting", [generate], [*BINS, "cig-runtime"])
    train(counting, counts)
    split = SPLIT if target in IN_ORDER else []
    use = [f"-Cprofile-use={counts.whole.as_posix()}", *split]
    made = build(target, folder, use, BINS, counting["cig-runtime"], counts.idle(pack_cold))
    check(made["cig-cherry"], counting["cig-cherry"])
    if target in IN_ORDER:
        in_order(made, counting["cig-runtime"])
        for path in made.values():
            say(pack_names.pack(path, ROOT))
            say(pack_cold.pack(path))
        # Each answer again, from programs that have to unpack what they come to.
        check(made["cig-cherry"], counting["cig-cherry"])
        crashes(made)


def in_order(made, runtime):
    """What a compile comes to lies together, or there is no release."""
    os.environ |= {"COMPILE_FIRST_RUNTIME": str(runtime), "CIG_SOURCE": str(source_of_cig())}
    sys.path.insert(0, str(ROOT / "ci"))
    import compile_first

    for name, path in made.items():
        pieces, functions, size = compile_first.together(name, path)
        say(f"a compile by {name} comes to {functions} functions, {size / 1e6:.1f} MB, in {pieces} pieces of 64 KB")
        if pieces > compile_first.PIECES:
            fail(f"that is more than {compile_first.PIECES}: the linker did not take the order of ci/compile_first.py")


def crashes(made):
    """A program that crashes says so itself and nobody else says a word. cigcompile writes a report, which begins with
    the function that it happened in."""
    with tempfile.TemporaryDirectory(prefix="cigcompile-build-") as home:
        for name, path in made.items():
            env = {"HOME": home, "TMPDIR": home, "PATH": "/usr/bin:/bin", "CIG_SEAL_KEY": "file", "CIG_INTERNAL_PANIC": name}
            ran = subprocess.run([str(path), "--version"], cwd=home, stdin=subprocess.DEVNULL, capture_output=True, timeout=60, env=env)
            said = ran.stderr.decode(errors="replace")
            if said.count(f"deliberate test panic (CIG_INTERNAL_PANIC={name})") != 1 or "libunwind" in said:
                fail(f"{name} crashes and says {said}")
        reports = [json.loads(p.read_text("utf-8")) for p in pathlib.Path(home).rglob("ashtray/*.json")]
        frames = [report["backtrace"] for report in reports]
        if len(frames) != 1 or not frames[0] or "cigcompile::run" not in frames[0][0]:
            fail(f"a crash in cigcompile's `run` is reported as {frames}")
    say("a crash names the function it happened in")


if __name__ == "__main__":
    main()
