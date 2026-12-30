#!/usr/bin/env python3
"""choices.py: does the plan choose right? Each loop of tests/loops.txt with the machine code the plan gives it, with all of it, and with none.

  choices.py --cc CIGCOMPILE --runtime CIG --out OUT.tsv [--loops tests/loops.txt] [--only TEXT] [--turns 100000]
             [--cpu N] [--runs 5] [--sudo] [--event instructions:u] [--cycles cycles:u]

A loop does one thing in each turn to values that the program has from elsewhere, and is a program for each kind of
value. Each is built twice: as anybody builds it (`plan`), and with a body for every function (`every`,
CIGCOMPILE_BODIES=every). The first one started with CIG_NATIVE=0 runs its bytecode (`none`). The three run by turns,
in an order drawn anew each time. What a program takes to start is counted once, with a loop that makes no turn, and
taken off. One row a loop: the median of the user cycles and of the machine instructions a turn, each way, and whether
all three printed the same. At the end it names the loops for which another choice than the plan's takes less than 0.95
of the cycles.
"""
import argparse, math, os, random, re, statistics, subprocess, sys, tempfile

from count import counted, env_for

HERE = os.path.dirname(os.path.abspath(__file__))
WAYS = ("plan", "every", "none")


def programs(path, only, turns):
    """The loops as programs, (name, script, turns) each: tests/steps.rs has the kinds of values and the functions."""
    test = open(os.path.join(HERE, "../../../../tests/steps.rs"), encoding="utf-8").read()
    kinds = test[test.index("const KINDS"):test.index("/// The functions that some of the loops call")]
    kinds = dict(re.findall(r'\(\s*"(\w+)",\s*r?#?"(\[.*?\])"#?,?\s*\)', kinds, re.S))
    called = re.search(r'const CALLED: &str = "(.*?)";', test, re.S)[1]
    for one in open(path, encoding="utf-8").read().split("\n\n"):
        lines = [line for line in one.split("\n") if line and not line.startswith("#")]
        if not lines:
            continue
        name, which = lines[0].split(": ")
        before = "".join("  %s\n" % line[9:] for line in lines[1:] if line.startswith("  before "))
        gives = ([line[8:] for line in lines[1:] if line.startswith("  gives ")] or ["s"])[0]
        turn = "".join(line + "\n" for line in lines[1:] if not line.startswith(("  before ", "  gives ")))
        for kind in which.split():
            # A loop with another one inside makes fewer turns.
            n = turns // 4 if "for " in turn or "while" in turn else turns
            values = kinds[kind].replace("\n", " ").replace('"', '\\"')
            script = ('%spull work(d, n) {\n  roll s = 0\n%s  for i in 0..n {\n%s  }\n  snuff [s, %s]\n}\n'
                      'exhale work(json.parse("%s"), %d)\n' % (called, before, turn, gives, values, n))
            if only in "%s, %s" % (name, kind):
                yield "%s, %s" % (name, kind), script, n


def measured(a, script, order):
    """The median cycles and instructions of the program, each way, and whether all runs printed the same."""
    # A program is 25 MB: made just before it runs, and gone behind it.
    with tempfile.TemporaryDirectory() as home:
        source = os.path.join(home, "loop.cig")
        open(source, "w", encoding="utf-8").write(script)
        for way, more in (("plan", {}), ("every", {"CIGCOMPILE_BODIES": "every"})):
            subprocess.run([a.cc, "build", source, "-o", os.path.join(home, way), "--runtime", a.runtime],
                           env=env_for(home, 0, more), cwd=home, check=True, capture_output=True)
        got, printed = {way: [] for way in WAYS}, set()
        for _ in range(a.runs):
            for way in order.sample(WAYS, 3):
                program = os.path.join(home, "every" if way == "every" else "plan")
                env = env_for(home, 0, {"CIG_NATIVE": "0"} if way == "none" else None)
                instructions, code, out, cycles = counted([program], env, home, a)
                if code != 0 or not instructions or not cycles:
                    sys.exit("%s: ended with %s and %s instructions" % (way, code, instructions))
                got[way].append((cycles, instructions))
                printed.add(out)
        return [[statistics.median(run[k] for run in got[way]) for way in WAYS] for k in (0, 1)], len(printed) == 1


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--cc", required=True)
    p.add_argument("--runtime", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--loops", default=os.path.join(HERE, "../../../../tests/loops.txt"))
    p.add_argument("--only", default="")
    p.add_argument("--turns", type=int, default=100_000)
    p.add_argument("--cpu", type=int, default=0)
    p.add_argument("--runs", type=int, default=5)
    p.add_argument("--sudo", action="store_true")
    p.add_argument("--event", default="instructions:u")
    p.add_argument("--cycles", default="cycles:u")
    a = p.parse_args()
    order, rows, start = random.Random(5), [], None
    all_of = list(programs(os.path.abspath(a.loops), a.only, a.turns))
    if not all_of:
        sys.exit("no loop has %r in its name" % a.only)
    empty = next(programs(os.path.abspath(a.loops), "", 0))
    for name, script, turns in [empty] + all_of:
        got, same = measured(a, script, order)
        if start is None:
            start = got
            continue
        middle = [[(got[k][w] - start[k][w]) / turns for w in range(3)] for k in (0, 1)]
        rows.append((name, *middle[0], *middle[1], "yes" if same else "NO"))
        print("%-34s %8.1f %8.1f %8.1f cycles a turn" % (name, *middle[0]), flush=True)
    with open(a.out, "w", encoding="utf-8") as f:
        f.write("loop\t" + "\t".join("%s_%s" % (what, way) for what in ("cycles", "instructions") for way in WAYS) + "\tsame\n")
        for row in rows:
            f.write("\t".join(x if isinstance(x, str) else "%.1f" % x for x in row) + "\n")
    worse = sorted((min(r[2], r[3]) / r[1], r[0]) for r in rows if min(r[2], r[3]) < 0.95 * r[1])
    for ratio, name in worse:
        print("%-34s another choice takes %.2f of the plan's cycles" % (name, ratio))
    best = math.exp(statistics.fmean(math.log(min(r[1:4]) / r[1]) for r in rows))
    print("%d loops, %d with a better choice; the best choice each time takes %.3f of the plan's" % (len(rows), len(worse), best))


main()
