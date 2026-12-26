#!/usr/bin/env python3
"""count.py: machine instructions (user mode) of programs as stage b, stage c, and stage c with CIG_NATIVE=0.

  count.py --cc CIGCOMPILE --runtime CIG --programs DIR --out OUT.tsv
           [--only a,b] [--label L] [--cpu N] [--runs 5] [--steps 0] [--sudo]
           [--event instructions:u] [--build-env K=V ...] [--keep DIR]

Every `NAME.cig` and `NAME.cigar` of DIR is built twice with CIGCOMPILE on the runtime CIG (`--stage b` and `--stage c`),
and counted on three sides: `b`, `c`, and `off` (the stage c program started with `CIG_NATIVE=0`, so it
runs its bytecode and never loads its native code). Each side gets a scratch home, is run once to warm,
then counted RUNS times under `perf stat` held to one CPU; the least count is the figure and the most is
kept beside it. A run counts only when it exits 0 and prints what the program's `.expect` file holds
(or, without one, what the stage b program prints, run once for that in the first side's scratch home).

One row a side: label, program, side, least, most, runs, status, native (what of the program has machine
code, from the build's JSON), sha256 of the built program, and the least cycles of the same runs. Read
the instructions as the measurement (they repeat to about 0.1%) and the cycles as a second opinion: they
move with whatever else the machine is doing.
"""
import argparse, hashlib, json, os, shutil, subprocess, sys, tempfile


def env_for(home, steps, extra=None):
    e = {"PATH": "/usr/bin:/bin", "HOME": home, "CIGSCRIPT_HOME": os.path.join(home, "cig"),
         "XDG_CONFIG_HOME": os.path.join(home, "config"), "XDG_DATA_HOME": os.path.join(home, "data"),
         "XDG_CACHE_HOME": os.path.join(home, "cache"), "XDG_STATE_HOME": os.path.join(home, "state"),
         "CIG_SEAL_KEY": "file", "CIG_DOCTOR": "0", "NO_COLOR": "1", "CIG_REPORTS": "never", "TZ": "UTC",
         "CIG_MAX_STEPS": str(steps)}
    e.update(extra or {})
    return e


def counted(argv, env, cwd, a):
    """One run under perf: (instructions or None, exit code, stdout, cycles or None)."""
    envs = ["%s=%s" % kv for kv in env.items()]
    perf = ["taskset", "-c", str(a.cpu), "perf", "stat", "-x", ",", "-e", a.event + "," + a.cycles, "--"]
    if a.sudo:
        # perf as root, the counted program as the caller.
        cmd = ["sudo", "-n"] + perf + ["setpriv", "--reuid", str(os.getuid()), "--regid", str(os.getgid()),
                                         "--init-groups", "env", "-i"] + envs + argv
    else:
        cmd = perf + ["env", "-i"] + envs + argv
    p = subprocess.run(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=600)
    total = cycles = None
    for line in p.stderr.splitlines():
        f = line.split(",")
        # A hybrid processor has a line a core kind; the kinds the CPU is not of are "<not counted>".
        if len(f) > 2 and "instructions" in f[2] and f[0].isdigit():
            total = (total or 0) + int(f[0])
        if len(f) > 2 and "cycles" in f[2] and f[0].isdigit():
            cycles = (cycles or 0) + int(f[0])
    return total, p.returncode, p.stdout, cycles


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def summary(obj):
    """What of a stage c build has machine code, from `cigcompile --json build`."""
    n = obj.get("native")
    if obj.get("stage") != "c" or not isinstance(n, dict):
        return "none"
    parts = []
    if n.get("top"):
        parts.append("top")
    total = (n.get("compiled") or 0) + (n.get("left") or 0)
    if total:
        parts.append("%s/%s fn" % (n.get("compiled"), total))
    # How many functions have a body and how many bytes of machine code the program carries: a plan
    # that changes shows here.
    parts.append("%s bodies, %s bytes" % (n.get("bodies", "?"), n.get("bytes", "?")))
    return ", ".join(parts)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cc", required=True)
    ap.add_argument("--runtime", required=True)
    ap.add_argument("--programs", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--label", default="")
    ap.add_argument("--cpu", default="2")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--steps", default="0")
    ap.add_argument("--sudo", action="store_true")
    ap.add_argument("--event", default="instructions:u")
    ap.add_argument("--cycles", default="cycles:u")
    ap.add_argument("--build-env", action="append", default=[])
    ap.add_argument("--keep", default="")
    ap.add_argument("--sides", default="b,c,off")
    a = ap.parse_args()
    cc, rt, progs = os.path.abspath(a.cc), os.path.abspath(a.runtime), os.path.abspath(a.programs)
    only = [x for x in a.only.split(",") if x]
    # A program is NAME.cig or, in CigarScript, NAME.cigar: the compiler takes either.
    ext = {os.path.splitext(f)[0]: os.path.splitext(f)[1] for f in os.listdir(progs)
           if os.path.splitext(f)[1] in (".cig", ".cigar")}
    names = [n for n in sorted(ext) if not only or n in only]
    work = os.path.abspath(a.keep) if a.keep else tempfile.mkdtemp(prefix="count-")
    os.makedirs(work, exist_ok=True)
    sides = a.sides.split(",")
    rows = []
    try:
        for name in names:
            src = os.path.join(progs, name + ext[name])
            want = None
            if os.path.isfile(os.path.join(progs, name + ".expect")):
                with open(os.path.join(progs, name + ".expect")) as f:
                    want = f.read()
            built, native = {}, "-"
            bhome = os.path.join(work, "home-build")
            os.makedirs(bhome, mode=0o700, exist_ok=True)
            benv = env_for(bhome, a.steps, {"CIGCOMPILE_RUNTIME": rt, "CIGCOMPILE_OFFLINE": "1"})
            benv.update(kv.split("=", 1) for kv in a.build_env)
            for stage in ("b", "c"):
                out = os.path.join(work, "%s.%s" % (name, stage))
                p = subprocess.run([cc, "--json", "build", src, "-o", out, "--stage", stage, "--runtime", rt],
                                   env=benv, cwd=work, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                   timeout=600)
                if p.returncode != 0 or not os.path.isfile(out):
                    built[stage] = None
                    sys.stderr.write("build failed: %s stage %s: %s\n" % (name, stage, (p.stderr or p.stdout)[:400]))
                    continue
                built[stage] = out
                if stage == "c":
                    with open(os.path.join(work, name + ".plan"), "w") as f:
                        f.write(p.stderr)
                    for line in p.stdout.splitlines():
                        try:
                            native = summary(json.loads(line))
                        except ValueError:
                            pass
            for side in sides:
                prog = built.get("b" if side == "b" else "c")
                if not prog:
                    rows.append((a.label, name, side, 0, 0, 0, "BUILD-FAILED", native, "-", 0))
                    continue
                home = os.path.join(work, "home-%s-%s" % (name, side))
                shutil.rmtree(home, ignore_errors=True)
                os.makedirs(home, mode=0o700)
                cwd = os.path.join(work, "run-%s-%s" % (name, side))
                shutil.rmtree(cwd, ignore_errors=True)
                os.makedirs(cwd)
                env = env_for(home, a.steps, {"CIG_NATIVE": "0"} if side == "off" else None)
                if want is None:
                    # No `.expect` file: every side is held to what the stage b program prints, whether
                    # or not stage b is one of the sides counted.
                    if not built.get("b"):
                        rows.append((a.label, name, side, 0, 0, 0, "FAILED no stage b program to hold it to", native, "-", 0))
                        continue
                    first = subprocess.run([built["b"]], env=env, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                           text=True, timeout=600)
                    if first.returncode != 0:
                        rows.append((a.label, name, side, 0, 0, 0, "FAILED the stage b program exits %s" % first.returncode,
                                     native, "-", 0))
                        continue
                    want = first.stdout
                warm = subprocess.run(["taskset", "-c", str(a.cpu), prog], env=env, cwd=cwd, stdout=subprocess.PIPE,
                                      stderr=subprocess.PIPE, text=True, timeout=600)
                runs = [counted([prog], env, cwd, a) for _ in range(a.runs)]
                ok = warm.returncode == 0 and warm.stdout == want and all(
                    r[0] and r[1] == 0 and r[2] == want for r in runs)
                status = "ok" if ok else "FAILED exit %s %s" % (warm.returncode, warm.stderr.strip()[:80].replace("\n", " "))
                counts = [r[0] for r in runs if r[0]]
                cycles = [r[3] for r in runs if r[3]]
                rows.append((a.label, name, side, min(counts) if counts else 0, max(counts) if counts else 0,
                             len(counts), status, native, sha256(prog), min(cycles) if cycles else 0))
                shutil.rmtree(home, ignore_errors=True)
                shutil.rmtree(cwd, ignore_errors=True)
                print("\t".join(str(x) for x in rows[-1][:7] + rows[-1][9:]), flush=True)
            shutil.rmtree(bhome, ignore_errors=True)
    finally:
        with open(a.out, "w") as f:
            f.write("label\tprogram\tside\tleast\tmost\truns\tstatus\tnative\tsha256\tcycles_least\n")
            for r in rows:
                f.write("\t".join(str(x) for x in r) + "\n")
        if not a.keep:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
