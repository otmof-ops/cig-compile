#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
"""cig's own back end beside Cranelift on the machine this runs on: how fast the
code of each is, how long each takes to make it, and how large it is. These are
three of the four gates a target's default is switched by (#144; decision 0016
has x86-64's). The fourth, whether the code is right, is the differential
suite's.

usage: back-ends.py --bin DIR [--runs N] [--layouts L] [--only A,B] [--json FILE] FOLDER...

DIR holds `cig`, `cig-cherry` and `cigcompile`, built as a release is. Each
FOLDER holds scripts (`.cig`) and typed programs (`.cigar`), and beside one that
says so what it has to print (`NAME.expect`).

Fast: each is run with the machine code of both, as a built program, and a script
warmed as well, by turns, and what a processor worked for the process is compared.
Where a program's heap begins depends on the length of its path, and that alone
moves a program by up to a tenth (`words`), so the runs are spread over L paths
of different lengths, and each is set against the ones of its own path. A side
is faster or slower where a Mann-Whitney test says so at p < 0.01 and it is by
2% or more; anything else is the same. Every run has to print what the others
print.

Quick to compile, and small: `cig-cherry entries` from the script's text to the
section, for what the plan picks and for every function. A `.cigar` file is none
of its inputs: `cigcompile` lowers it to a script first, and from there on the two
are one way.
"""
import argparse
import json
import math
import os
import pathlib
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile

SIDES = ("cranelift", "own")
ARCH = {"x86_64": "x86-64", "aarch64": "aarch64", "arm64": "aarch64"}[platform.machine()]
FOOTER = 80  # a section's last bytes; its code's length is 20 bytes into them


def worked(command, env, cwd, given=None):
    """What a processor worked for `command`, in ms, and what it printed."""
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        with open(given or os.devnull, "rb") as standard_input:
            child = subprocess.Popen(command, env=env, cwd=cwd, stdin=standard_input, stdout=out, stderr=err)
            _, status, used = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
        out.seek(0)
        err.seek(0)
        if child.returncode != 0:
            sys.exit(f"{' '.join(map(str, command))}: exit {child.returncode}\n{err.read().decode(errors='replace')[:600]}")
        return (used.ru_utime + used.ru_stime) * 1000, out.read()


def lower_by_chance(a, b):
    """The Mann-Whitney test, both ways: how likely two samples of one side are this far apart."""
    both = sorted([(x, 0) for x in a] + [(x, 1) for x in b])
    ranks, ties, i = 0.0, 0.0, 0
    while i < len(both):
        j = i
        while j < len(both) and both[j][0] == both[i][0]:
            j += 1
        ranks += (i + j + 1) / 2 * sum(1 for _, side in both[i:j] if side == 0)
        ties += (j - i) ** 3 - (j - i)
        i = j
    n, m = len(a), len(b)
    u = ranks - n * (n + 1) / 2
    spread = math.sqrt(n * m / 12 * ((n + m + 1) - ties / ((n + m) * (n + m - 1))))
    return 1.0 if spread == 0 else math.erfc(abs(u - n * m / 2) / spread / math.sqrt(2))


def mean(ratios):
    return math.exp(sum(map(math.log, ratios)) / len(ratios)) if ratios else float("nan")


def main():
    asked = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    asked.add_argument("--bin", required=True)
    asked.add_argument("--runs", type=int, default=101, help="samples a side")
    asked.add_argument("--layouts", type=int, default=12, help="paths they are spread over")
    asked.add_argument("--compiles", type=int, default=9, help="compiles a side")
    asked.add_argument("--only", default="")
    asked.add_argument("--json")
    asked.add_argument("folders", nargs="+")
    a = asked.parse_args()
    tools = pathlib.Path(a.bin).resolve()
    only = set(filter(None, a.only.split(",")))
    programs = [p for f in a.folders for p in sorted(pathlib.Path(f).iterdir()) if p.suffix in (".cig", ".cigar") and (not only or p.stem in only)]
    scripts = [p for p in programs if p.suffix == ".cig"]
    typed = [p for p in programs if p.suffix == ".cigar"]
    if not programs:
        sys.exit("no program to run")
    work = pathlib.Path(tempfile.mkdtemp(prefix="back-ends-"))
    each = max(1, math.ceil(a.runs / a.layouts))
    base = {
        "PATH": f"{tools}:/usr/bin:/bin", "NO_COLOR": "1", "CIG_SEAL_KEY": "file", "CIG_REPORTS": "never", "CIG_DOCTOR": "0",
        "CIG_WARM": "off", "CIG_PROFILE": "off", "CIG_MAX_STEPS": "0",
    }

    def home(name):
        at = work / name
        (at / "c").mkdir(parents=True)
        return {**base, "HOME": str(at), "CIGSCRIPT_HOME": str(at / "c")}

    def compared(script, way):
        """The two sides of one script by turns, over every path: what each took, or None where neither back end makes code for it."""
        text, took, printed = script.read_bytes(), {s: [] for s in SIDES}, None
        expected = script.with_suffix(".expect")
        if expected.exists():
            printed = expected.read_bytes()
        for layout in range(a.layouts):
            at = work / f"{way}-{script.stem}-{layout}"
            at.mkdir()
            name = "x" * (1 + 5 * layout) + script.suffix
            (at / name).write_bytes(text)
            run = {}
            for side in SIDES:
                env = home(f"{at.name}/home-{side}")
                if way == "warmed":
                    said = subprocess.run([tools / "cig", "cherry", "warm", name], env={**env, "CIG_BACKEND": side}, cwd=at, capture_output=True, text=True)
                    if not said.stdout.startswith("warmed"):
                        shutil.rmtree(at)
                        return None
                    run[side] = ([str(tools / "cig"), "run", name], env)
                else:
                    program = f"{side:9}".replace(" ", "x") + "x" * (5 * layout)
                    said = subprocess.run(
                        [tools / "cigcompile", "build", "--stage", "c", "--backend", side, "--runtime", tools / "cig", "-o", program, "--json", name],
                        env=env, cwd=at, capture_output=True, text=True)
                    lines = said.stdout.strip().splitlines()
                    if said.returncode != 0 or not lines or json.loads(lines[-1]).get("stage") != "c":
                        shutil.rmtree(at)
                        return None
                    run[side] = ([str(at / program)], env)
            here = {s: [] for s in SIDES}
            for i in range(each + 1):
                for side in SIDES if i % 2 else SIDES[::-1]:
                    ms, out = worked(run[side][0], run[side][1], at)
                    printed = out if printed is None else printed
                    if out != printed:
                        sys.exit(f"{script.name}, {way}, by {side}: it printed something else\n{out[:300]}\n{printed[:300]}")
                    if i:
                        here[side].append(ms)
            middle = statistics.median(here["cranelift"] + here["own"])
            for side in SIDES:
                took[side] += [ms / middle for ms in here[side]]
            took.setdefault("ms", []).append(statistics.median(here["cranelift"]))
            shutil.rmtree(at)
        return took

    rows = {"machine": platform.processor() or platform.machine(), "arch": ARCH, "runs": each * a.layouts, "layouts": a.layouts, "fast": [], "compile": []}
    ways = [(way, of) for way, of in (("built", scripts), ("warmed", scripts), ("typed", typed)) if of]
    for way, of in ways:
        said = {"typed": "`.cigar` programs, built"}.get(way, way)
        print(f"\n### {said}: our own of Cranelift's time\n\n| program | ms by Cranelift | our own | p | |\n|---|---:|---:|---:|---|")
        for script in of:
            took = compared(script, way)
            if took is None:
                continue
            ratio = statistics.median(took["own"]) / statistics.median(took["cranelift"])
            p = lower_by_chance(took["own"], took["cranelift"])
            verdict = "same" if p >= 0.01 or abs(ratio - 1) < 0.02 else "faster" if ratio < 1 else "**slower**"
            ms = statistics.median(took["ms"])
            rows["fast"].append({"way": way, "script": script.stem, "ms": ms, "ratio": ratio, "p": p, "verdict": verdict.strip("*"), "own": took["own"], "cranelift": took["cranelift"]})
            print(f"| {script.stem} | {ms:.2f} | {ratio:.3f} | {p:.4f} | {verdict} |", flush=True)
    if scripts:
        print("\n### Compiling, from the text to the section: our own of Cranelift's\n\n| rule | scripts | time | bytes of code |\n|---|---:|---:|---:|")
    for rule in ("loops", "every") if scripts else ():
        for script in scripts:
            ms, size = {s: [] for s in SIDES}, {}
            for i in range(a.compiles):
                for side in SIDES if i % 2 else SIDES[::-1]:
                    command = [str(tools / "cig-cherry"), "entries", "--arch", ARCH, "--backend", side, "--rule", rule]
                    took, out = worked(command, base, work, script)
                    ms[side].append(took)
                    size[side] = int.from_bytes(out[-FOOTER + 20:-FOOTER + 24], "little") if len(out) >= FOOTER else 0
            rows["compile"].append({"rule": rule, "script": script.stem, "ms": {s: statistics.median(ms[s]) for s in SIDES}, "bytes": size})
        of = [r for r in rows["compile"] if r["rule"] == rule and r["bytes"]["own"] and r["bytes"]["cranelift"]]
        time = mean([r["ms"]["own"] / r["ms"]["cranelift"] for r in of])
        code = mean([r["bytes"]["own"] / r["bytes"]["cranelift"] for r in of])
        print(f"| {rule} | {len(of)} | {time:.3f} | {code:.3f} |", flush=True)
    print("\n| | programs | faster | same | slower | mean |\n|---|---:|---:|---:|---:|---:|")
    slower = 0
    for way, _ in ways:
        of = [r for r in rows["fast"] if r["way"] == way]
        count = {v: sum(r["verdict"] == v for r in of) for v in ("faster", "same", "slower")}
        slower += count["slower"]
        print(f"| {way} | {len(of)} | {count['faster']} | {count['same']} | {count['slower']} | {mean([r['ratio'] for r in of]):.3f} |")
    if a.json:
        pathlib.Path(a.json).write_text(json.dumps(rows))
    shutil.rmtree(work, ignore_errors=True)
    print(f"\n{slower} slower")


if __name__ == "__main__":
    main()
