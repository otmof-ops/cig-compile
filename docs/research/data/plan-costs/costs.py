#!/usr/bin/env python3
"""costs.py EVERY.tsv: what each statement of `micro/` costs a turn, from count.py's rows.

EVERY.tsv is `count.py --programs micro --sides c,off --build-env CIGCOMPILE_BODIES=every`: every
instruction that has machine code is machine code and the rest are stretches, whatever the plan would
say, so the same statement is measured both ways.

Each program is `base` with one statement more in its loop of 100,000 turns, so (program - base) / 100,000
is the statement's cost a turn: `off` is the interpreter's, `c` is machine code's. `arith` adds nine
plain instructions (a `steps` and eight proven int operations), which gives the cost of one plain
instruction each way. A statement's other programs add PLAIN such instructions and one or more
instructions that are not plain; what those cost as machine code beyond the interpreter is

    beyond = (c - off) + PLAIN * (plain in the interpreter - plain as machine code)

which is what the plan's figures `quick`, `quick_call`, `stretch` and a failed guess stand for.
Two tables: machine instructions (exact to about 0.1%) and cycles (the least of the runs; a second
opinion, and the nearer one to time).
"""
import csv, sys

TURNS = 100000
# program: (plain instructions added, what else the statement adds)
ADDS = {
    "arith": (9, ""),
    "constant": (1, "loadk of a string: quick, a path of the runtime's own"),
    "move": (1, "mov of a string: a guess that fails every turn, then quick"),
    "build": (2, "loadk of a string, interp (quick, second tier), mov of a string (fails, then quick)"),
    "has": (4, "loadk of a string, mov of a map (fails, then quick), callm has (quick, second tier)"),
    "map-set": (1, "setindex by a string: the index form fails every turn, then quick"),
    "map-get": (1, "getindex by a string: the index form fails every turn, then quick"),
    "list-mod": (2, ""),
    "list-get": (2, "getindex of a list by a proven int: inline, the list in view"),
    "field-get": (1, "getfield: inline, the map's values in view"),
    "push": (2, "mov of a list (fails, then quick), callm push (the runtime's own function)"),
    "stretch": (1, "mod of a float: a stretch of one instruction"),
}


def load(path):
    d = {}
    with open(path) as f:
        for r in csv.DictReader(f, delimiter="\t"):
            if r["status"] != "ok":
                sys.exit("%s: %s %s: %s" % (path, r["program"], r["side"], r["status"]))
            d[(r["program"], r["side"])] = (int(r["least"]), int(r["cycles_least"]), r["native"])
    return d


def table(d, col, unit, title):
    def turn(p, side):
        return (d[(p, side)][col] - d[("base", side)][col]) / TURNS
    print("### %s: %s a turn\n" % (title, unit))
    if ("empty", "off") in d:
        print("A turn of the base loop (two `steps`, an add, the loop's own instruction): %.1f in the interpreter, "
              "%.1f as machine code.\n" % ((d[("base", "off")][col] - d[("empty", "off")][col]) / TURNS,
                                         (d[("base", "c")][col] - d[("empty", "c")][col]) / TURNS))
    pi, pn = turn("arith", "off") / 9, turn("arith", "c") / 9
    print("One plain instruction: %.1f in the interpreter, %.1f as machine code (`arith` over its nine).\n" % (pi, pn))
    print("| program | plain added | interpreter | machine code | machine code - interpreter | beyond the interpreter, plain taken out | in plain interpreter instructions | what it adds |")
    print("|---|---:|---:|---:|---:|---:|---:|---|")
    for p, (plain, what) in ADDS.items():
        if (p, "c") not in d:
            continue
        if d[(p, "c")][2] == "none":
            print("| %s | %d | %.1f | no machine code | | | | %s |" % (p, plain, turn(p, "off"), what))
            continue
        off, c = turn(p, "off"), turn(p, "c")
        beyond = (c - off) + plain * (pi - pn)
        print("| %s | %d | %.1f | %.1f | %+.1f | %s | %s | %s |" % (
            p, plain, off, c, c - off, "%+.1f" % beyond if what else "", "%.1f" % (beyond / pi) if what else "", what))
    print()


def main():
    d = load(sys.argv[1])
    table(d, 0, "machine instructions", "Every instruction that has machine code")
    table(d, 1, "cycles", "Every instruction that has machine code")


if __name__ == "__main__":
    main()
