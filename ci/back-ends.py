#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
# SPDX-License-Identifier: FSL-1.1-ALv2
"""cig Flint beside Cranelift on the machine this runs on: how fast the
code of each is, how long each takes to make it, and how large it is. These are
three of the four gates a target's default is switched by (#144; decision 0016
has x86-64's). The fourth, whether the code is right, is the differential
suite's.

usage: back-ends.py --bin DIR [--runs N] [--layouts L] [--only A,B] [--json FILE]
                    [--cigar-src CHECKOUT] FOLDER...

DIR holds `cig`, `cig-cherry` and `cigcompile`, built as a release is. Each
FOLDER holds scripts (`.cig`) and typed programs (`.cigar`), and beside one that
says so what it has to print (`NAME.expect`).

CHECKOUT is a cigar-script checkout (`CIGARSCRIPT_SRC` where the option is not
given): the sixteen programs of its systems set (`bench/systems/programs`) join
the typed programs. Which they are, and which of them read a file, is the set's
own kit's to say (`bench/systems/run.py`, `SIZES`); the size each is run at is
this script's ([`SIZES`] below: one that takes 20 to 200 ms). An input is made
here as the kit makes it: a FASTA file by the set's `fasta` program, built by
`cigcompile`, and the JSON file by the kit's `make-json.py`. No `cigar` and no
other compiler is needed: `cigcompile` checks and lowers a `.cigar` file itself.

Every program that is not compared is named at the end with the reason: one of
which neither back end makes machine code, one that does not build, one whose
input could not be made.

Fast: each is run with the machine code of both, as a built program, and a script
warmed as well, by turns, and what a processor worked for the process is compared.
Where a program's heap begins depends on the length of its path, and that alone
moves a program by up to a tenth (`words`), so the runs are spread over L paths
of different lengths, and each is set against the ones of its own path. A side
is faster or slower where a Mann-Whitney test says so at p < 0.01 and it is by
2% or more; anything else is the same. Every run has to print what the others
print.

Quick to compile, and small: `cig-cherry entries` from the script's text to the
section, for what the plan picks and for every function. For a `.cigar` file the
text is the script `cigcompile` lowers it to, read out of the program it built
(its section `source`): from there on the two are one way. Beside it stands what
a whole `cigcompile build` of the file takes, so that it can be seen what part
of a build the generator is.
"""
import argparse
import ast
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
import zlib

SIDES = ("cranelift", "flint")
# The size each program of a cigar-script checkout's systems set is run at: the argument it is given, or the
# argument of what makes its input. Chosen so that a run takes 20 to 200 ms on the machines this runs on, start-up
# included, and a hundred samples a side of all of them stay well inside a job's time. The kit's own two sizes are
# for comparing languages: its small one runs from 3 ms (`regex-redux` at 30) to a second (`k-nucleotide` at
# 20,000). A program of the set that is not named here runs at the kit's small size, and is said to.
SIZES = {
    "nbody": 50000, "spectral-norm": 200, "fannkuch-redux": 9, "mandelbrot": 500, "binary-trees": 10,
    "fasta": 80000, "k-nucleotide": 2000, "reverse-complement": 40000, "pidigits": 300, "regex-redux": 500,
    "json": 400, "hashmap": 4000, "sort": 500000, "ray-tracer": 64, "tail": 10000,
}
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


def lowered_text(program):
    """The script a built program carries (its section `source`, cig-script's docs/PROGRAMS.md, format 2): what a
    `.cigar` file was lowered to. None where the bytes are no such program."""
    data = pathlib.Path(program).read_bytes()
    end = len(data) - 56
    if end < 0 or data[end:end + 8] != b"CIGPROG2":
        return None
    payload, count = int.from_bytes(data[end + 8:end + 16], "little"), int.from_bytes(data[end + 20:end + 22], "little")
    for i in range(count):
        entry = data[end - (count - i) * 64:end - (count - i - 1) * 64]
        if entry[:8].rstrip(b"\0") == b"source":
            at, size = int.from_bytes(entry[16:24], "little"), int.from_bytes(entry[24:32], "little")
            body = data[end - payload + at:end - payload + at + size]
            return zlib.decompress(body, -15) if entry[10] == 1 else body
    return None


def named_in(script, name):
    """What `script`, a Python file, gives `name` at its top, where that is written out as a value."""
    for node in ast.parse(script.read_text()).body:
        if isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id == name for t in node.targets):
            return ast.literal_eval(node.value)
    sys.exit(f"{script} gives {name} no value this can read")


def systems_set(checkout, only):
    """The programs of a cigar-script checkout's systems set, each with the size it is run at and the kind of
    input it reads (none for most); and the ones left out, each with why."""
    kit = pathlib.Path(checkout).resolve() / "bench" / "systems"
    if not (kit / "run.py").is_file() or not (kit / "programs").is_dir():
        # A checkout from before the set was added: said, and the rest goes on.
        return None, [], [("the systems set", f"{checkout} has no bench/systems: a cigar-script commit from before the set")]
    sizes, twins = named_in(kit / "run.py", "SIZES"), named_in(kit / "run.py", "LIBRARY")
    found, left = [], []
    for name, size in sizes.items():
        path = kit / "programs" / f"{name}.cigar"
        if only and name not in only:
            continue
        if not path.is_file():
            left.append((name, "the checkout has no programs/%s.cigar" % name))
            continue
        if size["small"] is None:
            left.append((name, "it takes no size: a run of it is a program's start, a few milliseconds"))
            continue
        if name not in SIZES:
            print(f"note: {name} is a program of the systems set this script has no size for: it runs at the kit's small one, {size['small']}", file=sys.stderr)
        found.append((path, SIZES.get(name, size["small"]), size.get("input")))
    for name, twin in twins.items():
        if not only or name in only:
            left.append((name, f"it does the job of `{twin}` with the standard library, and is none of the sixteen"))
    return kit, found, left


def main():
    asked = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    asked.add_argument("--bin", required=True)
    asked.add_argument("--runs", type=int, default=101, help="samples a side")
    asked.add_argument("--layouts", type=int, default=12, help="paths they are spread over")
    asked.add_argument("--compiles", type=int, default=9, help="compiles a side")
    asked.add_argument("--only", default="")
    asked.add_argument("--json")
    asked.add_argument("--cigar-src", default=os.environ.get("CIGARSCRIPT_SRC", ""), help="a cigar-script checkout, for its systems set")
    asked.add_argument("folders", nargs="*")
    a = asked.parse_args()
    tools = pathlib.Path(a.bin).resolve()
    only = set(filter(None, a.only.split(",")))
    programs = [p for f in a.folders for p in sorted(pathlib.Path(f).iterdir()) if p.suffix in (".cig", ".cigar") and (not only or p.stem in only)]
    scripts = [p for p in programs if p.suffix == ".cig"]
    typed = [p for p in programs if p.suffix == ".cigar"]
    # What a program is given: an argument, for the programs of the systems set. And who is left out, and why.
    given, left_out, kit, reads = {}, [], None, {}
    if a.cigar_src:
        kit, of_the_set, left = systems_set(a.cigar_src, only)
        left_out += [{"way": "typed", "script": name if " " in name else f"systems/{name}", "why": why} for name, why in left]
        for path, size, kind in of_the_set:
            typed.append(path)
            given[path] = str(size)
            if kind:
                reads[path] = (kind, size)
    if not scripts and not typed:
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

    # The script each typed program was lowered to, kept where it is first built; and the home of what makes inputs.
    lowered, made = {}, {}

    def name_of(script):
        """What a program is called in the tables: its file's name, and for one of the systems set the set's name
        in front, since that set and `bench/typed` each have an `nbody`."""
        return f"systems/{script.stem}" if script in given else script.stem

    def left(script, way, why):
        left_out.append({"way": way, "script": name_of(script), "why": why})

    def made_input(kind, size):
        """The file a program of the systems set reads, made once: the set's own `fasta` program writes one, `make-json.py` the other."""
        path = work / "inputs" / f"{kind}-{size}.{'json' if kind == 'json' else 'txt'}"
        if path.exists():
            return path, None
        path.parent.mkdir(exist_ok=True)
        if kind == "json":
            said = subprocess.run([sys.executable, kit / "make-json.py", str(size), path], capture_output=True, text=True)
            return (path, None) if said.returncode == 0 else (None, f"make-json.py: {said.stderr.strip()[:200]}")
        maker = work / "inputs" / "fasta"
        if not made:
            made["home"] = home("inputs/home")
        env = made["home"]
        if not maker.exists():
            said = subprocess.run([tools / "cigcompile", "build", "--runtime", tools / "cig", "-o", maker, kit / "programs" / "fasta.cigar"], env=env, capture_output=True, text=True)
            if said.returncode != 0:
                return None, f"the set's `fasta`, which makes its input, does not build: {said.stderr.strip()[:200]}"
        with open(path, "wb") as out:
            said = subprocess.run([maker, "--", str(size)], env=env, stdout=out, stderr=subprocess.PIPE)
        if said.returncode != 0 or path.stat().st_size == 0:
            path.unlink()
            return None, f"the set's `fasta` wrote no input: {said.stderr.decode(errors='replace').strip()[:200]}"
        return path, None

    def compared(script, way):
        """The two sides of one script by turns, over every path: what each took, or None where it is left out, with why."""
        text, took, printed = script.read_bytes(), {s: [] for s in SIDES}, None
        argument = given.get(script)
        if script in reads:
            argument, why = made_input(*reads[script])
            if argument is None:
                return left(script, way, why)
        arguments = [] if argument is None else ["--", str(argument)]
        expected = script.with_suffix(".expect")
        if expected.exists():
            printed = expected.read_bytes()
        for layout in range(a.layouts):
            at = work / f"{way}-{name_of(script).replace('/', '-')}-{layout}"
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
                        return left(script, way, f"`cig cherry warm` with {side} makes no machine code of it")
                    run[side] = ([str(tools / "cig"), "run", name], env)
                else:
                    program = f"{side:9}".replace(" ", "x") + "x" * (5 * layout)
                    said = subprocess.run(
                        [tools / "cigcompile", "build", "--stage", "c", "--backend", side, "--runtime", tools / "cig", "-o", program, "--json", name],
                        env=env, cwd=at, capture_output=True, text=True)
                    lines = said.stdout.strip().splitlines()
                    if said.returncode != 0 or not lines or json.loads(lines[-1]).get("stage") != "c":
                        shutil.rmtree(at)
                        if said.returncode == 0 and lines:
                            stage = json.loads(lines[-1]).get("stage")
                            return left(script, way, f"by {side} it is a stage {stage} program: nothing of it is machine code")
                        errors = [line for line in said.stderr.splitlines() if line.startswith("error")]
                        return left(script, way, f"`cigcompile build --stage c --backend {side}` refuses it: {(errors or ['it says nothing'])[0][:300]}")
                    run[side] = ([str(at / program)] + arguments, env)
                    if way == "typed" and script not in lowered:
                        text_of = lowered_text(at / program)
                        if text_of is not None:
                            (work / "lowered").mkdir(exist_ok=True)
                            lowered[script] = work / "lowered" / f"{name_of(script).replace('/', '-')}.cig"
                            lowered[script].write_bytes(text_of)
            here = {s: [] for s in SIDES}
            for i in range(each + 1):
                for side in SIDES if i % 2 else SIDES[::-1]:
                    ms, out = worked(run[side][0], run[side][1], at)
                    printed = out if printed is None else printed
                    if out != printed:
                        sys.exit(f"{script.name}, {way}, by {side}: it printed something else\n{out[:300]}\n{printed[:300]}")
                    if i:
                        here[side].append(ms)
            middle = statistics.median(here["cranelift"] + here["flint"])
            for side in SIDES:
                took[side] += [ms / middle for ms in here[side]]
            took.setdefault("ms", []).append(statistics.median(here["cranelift"]))
            shutil.rmtree(at)
        return took

    rows = {"machine": platform.processor() or platform.machine(), "arch": ARCH, "runs": each * a.layouts, "layouts": a.layouts, "fast": [], "compile": []}
    ways = [(way, of) for way, of in (("built", scripts), ("warmed", scripts), ("typed", typed)) if of]
    for way, of in ways:
        said = {"typed": "`.cigar` programs, built"}.get(way, way)
        print(f"\n### {said}: Flint's of Cranelift's time\n\n| program | ms by Cranelift | Flint | p | |\n|---|---:|---:|---:|---|")
        for script in of:
            took = compared(script, way)
            if took is None:
                continue
            ratio = statistics.median(took["flint"]) / statistics.median(took["cranelift"])
            p = lower_by_chance(took["flint"], took["cranelift"])
            verdict = "same" if p >= 0.01 or abs(ratio - 1) < 0.02 else "faster" if ratio < 1 else "**slower**"
            ms = statistics.median(took["ms"])
            rows["fast"].append({"way": way, "script": name_of(script), "ms": ms, "ratio": ratio, "p": p, "verdict": verdict.strip("*"), "flint": took["flint"], "cranelift": took["cranelift"]})
            print(f"| {name_of(script)} | {ms:.2f} | {ratio:.3f} | {p:.4f} | {verdict} |", flush=True)
    # What is compiled: a script's own text, and for a typed program the script it was lowered to.
    texts = [("scripts", script, script) for script in scripts] + [("typed", script, lowered[script]) for script in typed if script in lowered]
    if texts:
        print("\n### Compiling, from the text to the section: Flint's of Cranelift's\n\n| rule | | texts | time | bytes of code |\n|---|---|---:|---:|---:|")
    for rule in ("loops", "every") if texts else ():
        for kind, script, text in texts:
            ms, size = {s: [] for s in SIDES}, {}
            for i in range(a.compiles):
                for side in SIDES if i % 2 else SIDES[::-1]:
                    command = [str(tools / "cig-cherry"), "entries", "--arch", ARCH, "--backend", side, "--rule", rule]
                    took, out = worked(command, base, work, text)
                    ms[side].append(took)
                    size[side] = int.from_bytes(out[-FOOTER + 20:-FOOTER + 24], "little") if len(out) >= FOOTER else 0
            rows["compile"].append({"rule": rule, "kind": kind, "script": name_of(script), "ms": {s: statistics.median(ms[s]) for s in SIDES}, "bytes": size})
        for kind in ("scripts", "typed"):
            of = [r for r in rows["compile"] if r["rule"] == rule and r["kind"] == kind and r["bytes"]["flint"] and r["bytes"]["cranelift"]]
            if of:
                time = mean([r["ms"]["flint"] / r["ms"]["cranelift"] for r in of])
                code = mean([r["bytes"]["flint"] / r["bytes"]["cranelift"] for r in of])
                print(f"| {rule} | {kind} | {len(of)} | {time:.3f} | {code:.3f} |", flush=True)
    # What part of a whole build of a `.cigar` file the generator is: the file checked, lowered, compiled and
    # written as a program, beside the generator alone on the lowered text (the plan's rule, as a build has it).
    built = [script for script in typed if script in lowered]
    if built:
        print("\n### A build of a `.cigar` file, and the generator's part of it (cig Flint)\n\n| program | ms a build | ms the generator | its part |\n|---|---:|---:|---:|")
        rows["build"] = []
        for script in built:
            at = work / f"build-{name_of(script).replace('/', '-')}"
            at.mkdir()
            (at / f"x{script.suffix}").write_bytes(script.read_bytes())
            command = [str(tools / "cigcompile"), "build", "--stage", "c", "--backend", "flint", "--runtime", str(tools / "cig"), "-o", "program", f"x{script.suffix}"]
            whole = statistics.median([worked(command, home(f"{at.name}/home-{i}"), at)[0] for i in range(a.compiles)])
            shutil.rmtree(at)
            alone = next(r["ms"]["flint"] for r in rows["compile"] if r["rule"] == "loops" and r["kind"] == "typed" and r["script"] == name_of(script))
            rows["build"].append({"script": name_of(script), "ms": whole, "generator_ms": alone, "part": alone / whole})
            print(f"| {name_of(script)} | {whole:.1f} | {alone:.1f} | {alone / whole:.3f} |", flush=True)
        print(f"| mean | | | {mean([r['part'] for r in rows['build']]):.3f} |")
    print("\n| | programs | faster | same | slower | mean |\n|---|---:|---:|---:|---:|---:|")
    slower = 0
    for way, _ in ways:
        of = [r for r in rows["fast"] if r["way"] == way]
        count = {v: sum(r["verdict"] == v for r in of) for v in ("faster", "same", "slower")}
        slower += count["slower"]
        print(f"| {way} | {len(of)} | {count['faster']} | {count['same']} | {count['slower']} | {mean([r['ratio'] for r in of]):.3f} |")
    if left_out:
        print("\n### Left out\n\n| | program | why |\n|---|---|---|")
        for row in left_out:
            print(f"| {row['way']} | {row['script']} | {row['why']} |")
    rows["left_out"] = left_out
    if a.json:
        pathlib.Path(a.json).write_text(json.dumps(rows))
    shutil.rmtree(work, ignore_errors=True)
    print(f"\n{slower} slower, {len(left_out)} left out")


if __name__ == "__main__":
    main()
