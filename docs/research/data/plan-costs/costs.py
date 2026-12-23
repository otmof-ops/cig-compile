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

costs.py --terms EVERY.tsv AS-BUILT.tsv CARRIED.tsv LEFT.tsv: the ways into a body and out of it, in
machine instructions and in the plan's units (README, "Measured on 2026-12-22: the ways in and out").
AS-BUILT is `begin`, `begin-long` and `line-stretch` as a build makes them (`--sides c,off`, no build
environment). CARRIED and LEFT are `base`, `arith`, `move`, `enter` and `begin` with every instruction
machine code and the callee left to the interpreter, the call carried in a stretch and left to the VM's
own loop: two trial builds of the compiler, which the README describes.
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
    "row-get": (2, "getindex of a list of records (the item owns memory: quick), getfield of it (its fields asked for every turn)"),
    "row-set": (2, "the same getindex, setfield of it (its fields asked for every turn)"),
    "grid-get": (2, "getindex of a list of lists (quick), getindex of the item (its elements asked for every turn)"),
    "stretch": (1, "mod of a float: a stretch of one instruction"),
    "callf": (2, "callf of a pull that captures nothing: a stretch of one instruction, the call carried under the body"),
    "call-value": (2, "mov of a function (fails, then quick), call through it: a stretch of one instruction, the call carried"),
    "str-eq": (1, "eqj of two strings: a guess that fails every turn, then again"),
    "str-lt": (1, "ltj of two strings: a guess that fails every turn, then again"),
    "str-add": (1, "add of two strings: a guess that fails every turn, then quick"),
    "list-add": (1, "add of two lists: a guess that fails every turn, quick declines, then again"),
    "view": (3, "mod of a float (a stretch), then getindex of a list by a proven int: the list's elements are asked for again every turn"),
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


def terms(every, built, carried, left):
    """The ways in and out, from four files of rows."""
    unit = 0
    def turn(d, p, side):
        return (d[(p, side)][0] - d[("base", side)][0]) / TURNS
    def plain(d):
        return turn(d, "arith", "off") / 9, turn(d, "arith", "c") / 9
    def beyond(d, p, n):
        pi, pn = plain(d)
        return turn(d, p, "c") - turn(d, p, "off") + n * (pi - pn)
    e = load(every)
    pi, pn = plain(e)
    unit = pi / 15
    view = beyond(e, "view", 3) - beyond(e, "stretch", 1) - beyond(e, "list-get", 2)
    b = load(built)
    call = {p: (b[(p, "c")][0] - b[(p, "off")][0]) / TURNS for p in ("begin", "begin-long", "line-stretch")}
    # `begin-long` has 40 operations and 5 `steps` more than `begin`; `begin` has 7 `steps` and a move
    # beside its 40 operations, each taken at a plain instruction's saving.
    op = (call["begin-long"] - call["begin"] + 5 * (pi - pn)) / 40
    begin_out = call["begin"] - 40 * op + 8 * (pi - pn)
    c, l = load(carried), load(left)
    rows = [("`view`", view, "100", "`view` less `stretch` less `list-get`, every instruction machine code"),
            ("`begin` + `out`", begin_out, "70 + 50", "`begin` as built, its 40 operations taken out by `begin-long`"),
            ("a stretch in a function's own code", call["line-stretch"] - call["begin"], "120", "`line-stretch` less `begin`, as built")]
    for p in ("enter", "begin"):
        mv_c, mv_l = beyond(c, "move", 1), beyond(l, "move", 1)
        rows.append(("a `callf` carried, in `%s`" % p, beyond(c, p, 2) - mv_c, "120 + 0", "the call in a stretch, the callee interpreted"))
        rows.append(("`out` + `enter`, in `%s`" % p, beyond(l, p, 2) - mv_l, "50 + 250", "the call left to the VM's loop, the callee interpreted"))
    print("One plain instruction: %.1f in the interpreter, %.1f as machine code; a unit is %.3f machine instructions.\n" % (pi, pn, unit))
    print("| what | machine instructions | in units | in `COSTS` | how it was read |")
    print("|---|---:|---:|---:|---|")
    for what, v, has, how in rows:
        print("| %s | %.1f | %.0f | %s | %s |" % (what, v, v / unit, has, how))


def main():
    if sys.argv[1] == "--terms":
        return terms(*sys.argv[2:6])
    d = load(sys.argv[1])
    table(d, 0, "machine instructions", "Every instruction that has machine code")
    table(d, 1, "cycles", "Every instruction that has machine code")


if __name__ == "__main__":
    main()
