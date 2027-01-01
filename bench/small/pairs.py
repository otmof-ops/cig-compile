#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
"""Lists of a few items, by one or more builds of cig and its compiler beside
another: what each program of this folder takes, built by `cigcompile` with no
runs before it, and under `cig run` once its machine code is kept.

usage: pairs.py BASE NEW... [--only A,B] [--ways built,warmed] [--layouts 3]
                [--runs 3] [--most 1.02] [--mean 1.00] [--core N] [--sudo]
                [--rows FILE]

BASE and each NEW are folders that hold `cig`, `cig-cherry` and `cigcompile`,
built as a release is, from a pair of trees that belong together.

What counts is the processor's cycles outside of the kernel, by `perf stat`, and
beside them the instructions. The cycles of one program differ by up to a tenth
with the length of the path that it's started by, which moves its memory. So
each is run over L paths of different lengths, which are the same for all sides,
N times on each by turns, and the least of those counts. What's printed is the
mean of the ratios over the paths, and the least and the most of them.

Every run has to end by itself, with status 0, and to print what NAME.expect
says. No run has a limit to its steps (`CIG_MAX_STEPS=0`): a program that ends at
one has done a part of its work, and two of those look alike whatever they took.

First it says which builds it compares: the folder of each, its interface, and of
its `cigcompile` and its `cig` the version and how the file's sha256 begins. It ends
with status 1 if a program takes more than `--most` times the cycles of BASE, or all
38 together more than `--mean`. A few programs took more when lists of numbers came, and
stand below with how much and why (`KNOWN`). That's what they may take beside a build
without such lists, and no others may. Between two builds that have them nothing is
excused.

`--core` is the processor core to run on; without it that's the first fast one.
Where only root may count, `--sudo` has `sudo -n` start `perf`, and the program
runs as whoever called. `--rows` adds each run to a file: way, program, side,
path, round, cycles, instructions.
"""
import argparse
import hashlib
import math
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
FAST = pathlib.Path("/sys/devices/cpu_core")  # a processor with cores of several kinds has its fast ones here

# The first interface whose lists have numbers as such (decision 0057).
NUMBERS_SINCE = 23
MEMORY = "a loop might fill its list, so that has its memory at once: dearer by four cycles if nothing comes, and by 22 less for each item if something does"
# What was above 1.02 when they came, and was weighed (section 11 there): how it's run, the program, what
# it may take beside a build without them, and why.
KNOWN = {
    ("built", "empty-returned"): (1.11, MEMORY),
    ("built", "never-any"): (1.11, MEMORY),
    ("built", "stack-of-ints"): (1.08, "the length is asked for zero three times in a row: does the list lie another way, is there an item left, and once more by `pop`"),
    ("warmed", "stack-of-ints"): (1.09, "as where it's built"),
    ("warmed", "split"): (1.06, "`int` is a builtin, so the runtime goes over the three texts, and the first number says how the list lies that it makes"),
    ("warmed", "read-in-the-next-turn"): (1.03, "what takes longer raises and catches errors in the runtime and has no list in hand, and it's fewer instructions than before"),
}


def mean(ratios):
    return math.exp(sum(map(math.log, ratios)) / len(ratios))


def main():
    asked = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    asked.add_argument("sides", nargs="+", metavar="FOLDER")
    asked.add_argument("--only", default="")
    asked.add_argument("--ways", default="built,warmed")
    asked.add_argument("--layouts", type=int, default=3)
    asked.add_argument("--runs", type=int, default=3)
    asked.add_argument("--warm", type=int, default=4, help="runs before its machine code is taken for what it stays")
    asked.add_argument("--most", type=float, default=1.02)
    asked.add_argument("--mean", type=float, default=1.00)
    asked.add_argument("--core", type=int)
    asked.add_argument("--sudo", action="store_true")
    asked.add_argument("--rows")
    a = asked.parse_args()
    sides = [pathlib.Path(s).resolve() for s in a.sides]
    if len(sides) < 2:
        sys.exit("pairs.py: a base and at least one to hold against it")
    only = set(filter(None, a.only.split(",")))
    programs = [p for p in sorted(HERE.glob("*.cig")) if not only or p.stem in only]
    unknown = only - {p.stem for p in programs}
    if unknown or not programs:
        sys.exit(f"pairs.py: no such program: {', '.join(sorted(unknown)) or 'none at all'}")
    fast = (FAST / "cpus").read_text().strip() if (FAST / "cpus").exists() else "0"
    core = a.core if a.core is not None else int(fast.replace("-", ",").split(",")[0])
    events = "cpu_core/cycles/u,cpu_core/instructions/u" if FAST.exists() else "cycles:u,instructions:u"
    rows = open(a.rows, "a", encoding="utf-8") if a.rows else None
    work = pathlib.Path(tempfile.mkdtemp(prefix="small-"))
    # One letter for each side, so that no side has a longer path than another.
    at = {side: work / chr(ord("a") + i) for i, side in enumerate(sides)}

    def environment(side, layout=0):
        return {
            "PATH": "/usr/bin:/bin", "HOME": str(at[side]), "CIGSCRIPT_HOME": str(at[side] / "c"), "NO_COLOR": "1",
            "CIG_SEAL_KEY": "file", "CIG_REPORTS": "never", "CIG_DOCTOR": "0", "CIG_WARM": "off", "CIG_MAX_STEPS": "0",
            "PAD": "x" * (1 + 77 * layout),
        }

    def said_by(command, side):
        said = subprocess.run(command, env=environment(side), cwd=work, capture_output=True, text=True)
        if said.returncode != 0:
            sys.exit(f"{' '.join(map(str, command))}: status {said.returncode}\n{(said.stdout + said.stderr)[:600]}")
        return said.stdout

    def which(side, name):
        """The version of one of a build's programs, and the first digits of its file's sha256."""
        said = said_by([side / name, "--version"], side).split("\n")[0].strip()
        return f"{said} ({hashlib.sha256((side / name).read_bytes()).hexdigest()[:12]})"

    def interface(side):
        """What a build's two halves agree on, by its number."""
        said = said_by([side / "cig-cherry", "--versions"], side)
        return int(next(line for line in said.splitlines() if line.startswith("interface ")).split()[1])

    def counted(command, side, layout, expected, name):
        """The cycles and the instructions of one run, which has to end by itself and print what is expected."""
        env = [f"{k}={v}" for k, v in environment(side, layout).items()]
        run = ["env", "-i", *env, *map(str, command)]
        count = work / "count"
        perf = ["taskset", "-c", str(core), "perf", "stat", "-x", ",", "-o", str(count), "-e", events]
        if a.sudo:
            perf = ["sudo", "-n", *perf, "setpriv", f"--reuid={os.getuid()}", f"--regid={os.getgid()}", "--clear-groups"]
        said = subprocess.run(perf + run, cwd=work, capture_output=True)
        if said.returncode != 0:
            sys.exit(f"{name}: it ended with status {said.returncode}, by {side}\n{said.stderr.decode(errors='replace')[:600]}")
        if said.stdout != expected:
            sys.exit(f"{name}: it printed something else, by {side}\n{said.stdout[:300]}\n{expected[:300]}")
        counts = [line.split(",")[0] for line in count.read_text().splitlines() if "cycles" in line or "instructions" in line]
        if len(counts) != 2 or not all(c.isdigit() for c in counts):
            sys.exit(f"pairs.py: `perf stat` counts nothing here (--sudo?): {counts}")
        return tuple(map(int, counts))

    def made(way, program, side):
        """What is to be run, and built or warmed before."""
        if way == "built":
            to = at[side] / program.stem
            said_by([side / "cigcompile", "build", program, "-o", to, "--runtime", side / "cig"], side)
            return [to]
        run = [at[side] / "bin" / "cig", "run", program]
        for _ in range(a.warm):
            said_by(run, side)
            said_by([run[0], "cherry", "warm", program], side)
        return run

    above, known = [], []
    try:
        for side in sides:
            (at[side] / "bin").mkdir(parents=True)
            for name in ("cig", "cig-cherry"):
                shutil.copy(side / name, at[side] / "bin" / name)
            print(f"{side.name}: interface {interface(side)}, {which(side, 'cigcompile')}, {which(side, 'cig')}, in {side}")
        is_before = interface(sides[0]) < NUMBERS_SINCE
        for way in a.ways.split(","):
            print(f"\n{way:24}{'M cycles':>10}" + "".join(f"{side.name[-24:]:>42}" for side in sides[1:]))
            print(f"{'':34}" + f"{'mean':>18}{'least':>7}{'most':>7}{'instr.':>10}" * (len(sides) - 1))
            together = {side: [] for side in sides[1:]}
            less = {side: [] for side in sides[1:]}
            for program in programs:
                expected = program.with_suffix(".expect").read_bytes()
                run = {side: made(way, program, side) for side in sides}
                took, count = {side: [] for side in sides}, {}
                for layout in range(a.layouts):
                    best = {side: math.inf for side in sides}
                    for turn in range(a.runs):
                        for side in sides:
                            cycles, count[side] = counted(run[side], side, layout, expected, f"{way} {program.stem}")
                            best[side] = min(best[side], cycles)
                            if rows:
                                print(way, program.stem, side.name, layout, turn, cycles, count[side], sep="\t", file=rows, flush=True)
                    for side in sides:
                        took[side].append(best[side])
                line = f"{program.stem:24}{mean(took[sides[0]]) / 1e6:10.1f}"
                for side in sides[1:]:
                    ratios = [new / old for new, old in zip(took[side], took[sides[0]])]
                    together[side].append(mean(ratios))
                    less[side].append(count[side] / count[sides[0]])
                    line += f"{mean(ratios):18.3f}{min(ratios):7.3f}{max(ratios):7.3f}{less[side][-1]:10.3f}"
                    may, why = KNOWN.get((way, program.stem), (a.most, "")) if is_before else (a.most, "")
                    if mean(ratios) > max(may, a.most):
                        above.append(f"{way} {program.stem}, by {side.name}: {mean(ratios):.3f}")
                    elif mean(ratios) > a.most:
                        known.append(f"{way} {program.stem}, by {side.name}: {mean(ratios):.3f}, and may take {may}: {why}")
                print(line, flush=True)
            print(f"{'all together':34}" + "".join(f"{mean(together[side]):18.3f}{'':14}{mean(less[side]):10.3f}" for side in sides[1:]))
            if not only:
                above += [f"{way}, all together, by {side.name}: {mean(together[side]):.3f}" for side in sides[1:] if mean(together[side]) > a.mean]
    finally:
        shutil.rmtree(work)
    if known:
        print(f"\nabove {a.most}, and known:\n  " + "\n  ".join(known), flush=True)
    if above:
        sys.exit(f"\nabove {a.most} (or {a.mean} together):\n  " + "\n  ".join(above))


if __name__ == "__main__":
    main()
