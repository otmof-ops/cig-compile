// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `cigcompile bench` on the family's harness (#68, otmof-ops/cig-script#179):
//! its old flags still work, the program set is the pinned cig's, both sides of
//! a compiled-against-interpreted case run one runtime, and a build's phases
//! go to `CIG_TIMINGS_FD`.
//!
//! Every child process runs in a scratch home under a hard timeout.

use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;
use wait_timeout::ChildExt;

const RT: &str = env!("CARGO_BIN_EXE_cig-runtime");
const CC: &str = env!("CARGO_BIN_EXE_cigcompile");

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run_for(mut cmd: Command, secs: u64) -> Output {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("cannot start the command");
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = std::io::Read::read_to_end(&mut out, &mut v);
        v
    });
    let t2 = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = std::io::Read::read_to_end(&mut err, &mut v);
        v
    });
    let status = match child.wait_timeout(Duration::from_secs(secs)).unwrap() {
        Some(s) => s,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the command ran over {secs} s and was killed");
        }
    };
    Output {
        status,
        stdout: t1.join().unwrap(),
        stderr: t2.join().unwrap(),
    }
}

struct Sandbox {
    dir: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn write(&self, name: &str, content: &str) {
        let p = self.path().join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    /// The scratch environment: nothing of the developer's home, the pinned
    /// runtime of this build, never the network.
    fn env(&self, c: &mut Command) {
        c.current_dir(self.path())
            .env("HOME", self.path().join("home"))
            .env("CIGSCRIPT_HOME", self.path().join("home/cigscript"))
            .env("XDG_CONFIG_HOME", self.path().join("home/xdg-config"))
            .env("XDG_DATA_HOME", self.path().join("home/xdg-data"))
            .env("XDG_CACHE_HOME", self.path().join("home/xdg-cache"))
            .env("XDG_STATE_HOME", self.path().join("home/xdg-state"))
            .env("NO_COLOR", "1")
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_ENGINE", "tree")
            .env("CIG_DOCTOR", "0")
            .env("CIG_REPORTS", "never")
            .env("CIG_INTERNAL_TRACKER_DIR", self.path().join("tracker"))
            .env("CIG_UPDATE_MANIFEST", self.path().join("no-releases.json"))
            .env("CIGCOMPILE_RUNTIME", RT)
            .env("CIGCOMPILE_OFFLINE", "1")
            .env_remove("CIG_TIMINGS_FD")
            .env_remove("CIG_STATS_FD")
            .env_remove("CI");
    }

    fn cc(&self, args: &[&str]) -> Output {
        let mut c = Command::new(CC);
        self.env(&mut c);
        c.args(args);
        run_for(c, 300)
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// ----- cigcompile_bench_flags_still_work ---------------------------------------

/// The flags `cigcompile bench --help` listed before the front end (#68).
const OLD_FLAGS: &[&str] = &[
    "--runs",
    "--ref",
    "--markdown",
    "--set",
    "--runtime",
    "--budgets",
    "--orchestrate",
    "--alloc",
    "--only",
    "--against",
    "--current",
    "--trend",
];

/// The flags it gains.
const NEW_FLAGS: &[&str] = &[
    "--watch",
    "--timings",
    "--stats",
    "--syscalls",
    "--manifest",
    "--group",
    "--cig",
];

#[test]
fn cigcompile_bench_flags_still_work() {
    let s = Sandbox::new();
    let help = text(&s.cc(&["bench", "--help"]).stdout);
    for f in OLD_FLAGS.iter().chain(NEW_FLAGS) {
        assert!(help.contains(f), "`bench --help` lost {f}:\n{help}");
    }

    s.write("set/a.cig", "exhale 1\n");
    s.write("set/a.expect", "1\n");
    s.write("set/b.cig", "exhale 2\n");
    s.write("set/b.expect", "2\n");
    s.write("orch.cig", "exhale 3\n");
    // A cig that would fail if any of these reached it: the old flags are the
    // set harness's, they never go to `cig bench`.
    let nowhere = s.path().join("no-such-cig");
    let nowhere = nowhere.to_str().unwrap();

    // --runs, --set: the table, both programs, nothing WRONG.
    let o = s.cc(&["bench", "--set", "set", "--runs", "2", "--cig", nowhere]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out}{}", text(&o.stderr));
    assert!(out.lines().any(|l| l.starts_with("a ")), "{out}");
    assert!(out.lines().any(|l| l.starts_with("b ")), "{out}");

    // --markdown, and --json (cig's global flag): the same data.
    let out = text(
        &s.cc(&["bench", "--set", "set", "--runs", "2", "--markdown"])
            .stdout,
    );
    assert!(
        out.contains("| benchmark | stresses |") && out.contains("| `a` |"),
        "{out}"
    );
    let o = s.cc(&["--json", "bench", "--set", "set", "--runs", "2"]);
    let v: serde_json::Value = serde_json::from_str(text(&o.stdout).trim()).unwrap();
    assert_eq!(v["programs"].as_array().unwrap().len(), 2, "{v}");
    assert!(
        v["programs"][0]["interpreted"]["median_ms"].is_number(),
        "{v}"
    );

    // --only: the named one alone; a name that matches nothing is a usage error.
    let out = text(
        &s.cc(&["bench", "--set", "set", "--runs", "2", "--only", "b"])
            .stdout,
    );
    assert!(
        out.lines().any(|l| l.starts_with("b ")) && !out.lines().any(|l| l.starts_with("a ")),
        "{out}"
    );
    assert_eq!(
        s.cc(&["bench", "--set", "set", "--only", "nope"])
            .status
            .code(),
        Some(3)
    );

    // --runtime, --alloc, --orchestrate, --budgets, --ref.
    let o = s.cc(&["bench", "--set", "set", "--runs", "2", "--runtime", RT]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let o = s.cc(&[
        "--json", "bench", "--set", "set", "--runs", "2", "--alloc", RT,
    ]);
    // This runtime counts nothing, and says so behind its results.
    let counts = cfg!(feature = "alloc-count");
    let code = Some(if counts { 0 } else { 1 });
    assert_eq!(o.status.code(), code, "{}", text(&o.stderr));
    let v: serde_json::Value = serde_json::from_str(text(&o.stdout).trim()).unwrap();
    assert_eq!(v["programs"].as_array().unwrap().len(), 2, "{v}");
    let o = s.cc(&[
        "bench",
        "--set",
        "set",
        "--runs",
        "2",
        "--orchestrate",
        "orch.cig",
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(
        text(&o.stdout).contains("orchestrate"),
        "{}",
        text(&o.stdout)
    );
    let o = s.cc(&["bench", "--set", "set", "--runs", "2", "--budgets"]);
    assert!(
        matches!(o.status.code(), Some(0) | Some(1)),
        "{}",
        text(&o.stderr)
    );
    assert!(text(&o.stdout).contains("budget"), "{}", text(&o.stdout));
    let o = s.cc(&["bench", "--set", "set", "--runs", "1", "--ref"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));

    // --against with --current (and a saved result of its own harness): the
    // regression gate on two saved runs of the same programs passes.
    let saved = s
        .cc(&["--json", "bench", "--set", "set", "--runs", "3"])
        .stdout;
    fs::write(s.path().join("main.json"), &saved).unwrap();
    fs::write(s.path().join("pr.json"), &saved).unwrap();
    let o = s.cc(&["bench", "--against", "main.json", "--current", "pr.json"]);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}{}",
        text(&o.stdout),
        text(&o.stderr)
    );
}

/// The new flags go to `cig bench`; the old ones never do. A stand-in `cig`
/// records how it was called, and what the PATH looked like to its cases.
#[cfg(unix)]
#[test]
fn the_new_flags_are_handed_to_cig_bench() {
    use std::os::unix::fs::PermissionsExt;
    let s = Sandbox::new();
    let record = s.path().join("called.txt");
    let stand_in = s.path().join("stand-in-cig");
    fs::write(
        &stand_in,
        format!(
            "#!/bin/sh\nif [ \"$1\" = bench ] && [ \"$2\" = --help ]; then exit 0; fi\n{{ echo \"$@\"; echo \"$PATH\"; readlink -f \"$(command -v cig)\"; }} > '{}'\nexit 0\n",
            record.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&stand_in, fs::Permissions::from_mode(0o755)).unwrap();
    let cig = stand_in.to_str().unwrap();

    let o = s.cc(&[
        "bench",
        "--cig",
        cig,
        "--timings",
        "--runs",
        "3",
        "--group",
        "programs",
        "--markdown",
        "--against",
        "origin/main",
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let called = fs::read_to_string(&record).unwrap();
    let mut lines = called.lines();
    assert_eq!(
        lines.next().unwrap(),
        "bench bench/bench.toml --samples 3 --group programs --markdown --against origin/main --timings"
    );
    // While it runs, `cig` on the PATH is the runtime given, and cigcompile's
    // own folder is on the PATH too.
    let path = lines.next().unwrap();
    assert_eq!(
        Path::new(lines.next().unwrap()),
        fs::canonicalize(&stand_in).unwrap()
    );
    let ours = Path::new(CC).parent().unwrap().to_str().unwrap();
    assert!(path.split(':').any(|d| d == ours), "{path}");

    // `--against` of a saved result is the old gate and never reaches cig.
    fs::remove_file(&record).unwrap();
    s.write("main.json", "{}");
    let _ = s.cc(&[
        "bench",
        "--cig",
        cig,
        "--against",
        "main.json",
        "--current",
        "main.json",
    ]);
    assert!(!record.exists());

    // A cig without `bench` is said, with what to do instead, and exits 3.
    let old = s.path().join("old-cig");
    fs::write(&old, "#!/bin/sh\nexit 2\n").unwrap();
    fs::set_permissions(&old, fs::Permissions::from_mode(0o755)).unwrap();
    let o = s.cc(&["bench", "--cig", old.to_str().unwrap(), "--timings"]);
    assert_eq!(o.status.code(), Some(3));
    assert!(
        text(&o.stderr).contains("has no `bench` command"),
        "{}",
        text(&o.stderr)
    );
}

// ----- set_comes_from_the_pinned_cig -------------------------------------------

/// `bench/set.sha256`: (sha256, file name) of the pinned cig's compute set.
fn set_sums() -> Vec<(String, String)> {
    fs::read_to_string(root().join("bench/set.sha256"))
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (h, n) = l.split_once(' ').expect("sha256 then a name");
            (h.to_string(), n.trim().to_string())
        })
        .collect()
}

fn set_sh(s: &Sandbox, set_dir: &Path, sums: Option<&Path>) -> Output {
    let mut c = Command::new("sh");
    s.env(&mut c);
    c.arg(root().join("bench/set.sh")).arg("out");
    c.env("CIG_BENCH_SET", set_dir).env_remove("CIGSCRIPT_SRC");
    if let Some(p) = sums {
        c.env("CIG_BENCH_SUMS", p);
    }
    run_for(c, 120)
}

#[test]
fn set_comes_from_the_pinned_cig() {
    // The manifest and set.sha256 name the same programs: every one the
    // `programs` group runs is in the sums, as source and as expected output.
    let sums = set_sums();
    let names: Vec<&str> = sums.iter().map(|(_, n)| n.as_str()).collect();
    let manifest = fs::read_to_string(root().join("bench/bench.toml")).unwrap();
    let mut programs = 0;
    for line in manifest.lines() {
        if let Some(n) = line
            .strip_prefix("name  = \"compiled: ")
            .and_then(|r| r.strip_suffix('"'))
            .filter(|n| !n.contains(','))
        {
            assert!(
                names.contains(&format!("{n}.cig").as_str()),
                "{n}.cig is not in set.sha256"
            );
            assert!(
                names.contains(&format!("{n}.expect").as_str()),
                "{n}.expect is not in set.sha256"
            );
            programs += 1;
        }
    }
    assert_eq!(programs, 21);

    let s = Sandbox::new();
    // Against the pinned cig's own checkout, when there is one: every file
    // matches, and set.sh copies exactly the set.
    let src = std::env::var_os("CIGSCRIPT_SRC").map(PathBuf::from);
    match src.map(|p| p.join("bench/compute")).filter(|p| p.is_dir()) {
        Some(dir) => {
            for (want, name) in &sums {
                let have = sha(&fs::read(dir.join(name)).unwrap_or_default());
                assert_eq!(&have, want, "{name} is not the pinned cig's file");
            }
            let o = set_sh(&s, &dir, None);
            assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
            for (want, name) in &sums {
                assert_eq!(&sha(&fs::read(s.path().join("out").join(name)).unwrap()), want);
            }
        }
        None => eprintln!(
            "note: the pinned-cig half is skipped; CIGSCRIPT_SRC does not point at a cig checkout with bench/compute"
        ),
    }

    // A set that is not the sums' (one byte different, one file missing) is
    // refused by name, and a file that is not right is never copied.
    // A backslash in the set's path: sha256sum escapes such a name (every
    // Windows path), so the set must be hashed from stdin on every machine.
    let fake = s.path().join("fa\\ke");
    fs::create_dir_all(&fake).unwrap();
    fs::write(fake.join("a.cig"), "exhale 1\n").unwrap();
    fs::write(fake.join("a.expect"), "1\n").unwrap();
    fs::write(fake.join("b.cig"), "exhale 2\n").unwrap();
    let mine = s.path().join("mine.sha256");
    fs::write(
        &mine,
        format!(
            "{} a.cig\n{} a.expect\n{} b.cig\n{} b.expect\n",
            sha(b"exhale 1\n"),
            sha(b"1\n"),
            sha(b"exhale 2\n"),
            sha(b"2\n")
        ),
    )
    .unwrap();
    let o = set_sh(&s, &fake, Some(&mine));
    assert_eq!(o.status.code(), Some(3), "a missing file is a refusal");
    assert!(
        text(&o.stderr).contains("b.expect is not the pinned cig's"),
        "{}",
        text(&o.stderr)
    );
    fs::write(fake.join("b.expect"), "2\n").unwrap();
    fs::write(fake.join("a.cig"), "exhale 9\n").unwrap();
    fs::remove_dir_all(s.path().join("out")).unwrap();
    let o = set_sh(&s, &fake, Some(&mine));
    assert_eq!(o.status.code(), Some(3), "a changed byte is a refusal");
    assert!(
        text(&o.stderr).contains("a.cig is not the pinned cig's"),
        "{}",
        text(&o.stderr)
    );
    assert!(!s.path().join("out/a.cig").exists());
    assert!(s.path().join("out/b.cig").exists());
}

// ----- same_runtime_for_both_sides ---------------------------------------------

#[cfg(unix)]
/// A runtime that is not the one a program carries: the real one with a byte
/// more at the end.
fn other_runtime(s: &Sandbox) -> PathBuf {
    let mut bytes = fs::read(RT).unwrap();
    bytes.push(0);
    let p = s.path().join("other/cig");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    p
}

#[cfg(unix)]
#[test]
fn same_runtime_for_both_sides() {
    let s = Sandbox::new();
    s.write("generated/set/t.cig", "exhale 7\n");
    // `cig` on the PATH is the runtime; cigcompile is beside it.
    let bin = s.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(RT, bin.join("cig")).unwrap();
    std::os::unix::fs::symlink(CC, bin.join("cigcompile")).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let prep = |s: &Sandbox, path: &str| {
        let mut c = Command::new("sh");
        s.env(&mut c);
        c.env("PATH", path).env_remove("CIGCOMPILE_RUNTIME").args([
            root().join("bench/prep-program.sh").to_str().unwrap(),
            "t",
            "generated/prog",
        ]);
        run_for(c, 300)
    };
    let o = prep(&s, &path);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));

    // The program carries, byte for byte at its front, the runtime that
    // `cig run` is: the same sha256 on both sides.
    let rt = fs::read(RT).unwrap();
    let prog = fs::read(s.path().join("generated/prog/t")).unwrap();
    assert!(prog.len() > rt.len());
    assert_eq!(
        sha(&prog[..rt.len()]),
        sha(&rt),
        "the program carries another runtime"
    );
    let on_path = fs::read(bin.join("cig")).unwrap();
    assert_eq!(sha(&on_path), sha(&rt));

    // A program built on one runtime is not accepted as the other's: verify
    // names the difference, which is what prep-program.sh turns into a refusal.
    let other = other_runtime(&s);
    let mut c = Command::new(CC);
    s.env(&mut c);
    c.args([
        "verify",
        "generated/prog/t",
        "--script",
        "generated/set/t.cig",
        "--runtime",
        other.to_str().unwrap(),
    ]);
    let o = run_for(c, 120);
    assert_ne!(o.status.code(), Some(0), "{}", text(&o.stdout));

    // The same script, run interpreted and compiled, prints the same.
    let mut c = Command::new(bin.join("cig"));
    s.env(&mut c);
    c.args(["run", "generated/set/t.cig"]);
    let interpreted = run_for(c, 120);
    let mut c = Command::new(s.path().join("generated/prog/t"));
    s.env(&mut c);
    let compiled = run_for(c, 120);
    assert_eq!(interpreted.stdout, compiled.stdout);
    assert_eq!(text(&compiled.stdout).trim(), "7");
}

// ----- build_phases_on_the_fd --------------------------------------------------

/// `cigcompile build t.cig`, with descriptor 9 open on a file as the harness
/// hands it; returns the stderr and what the descriptor was given.
#[cfg(unix)]
fn build_with_fd(s: &Sandbox, var: Option<&str>, timings_flag: bool) -> (Output, String) {
    let fd_out = s.path().join("fd.out");
    fs::write(&fd_out, "").unwrap();
    let mut c = Command::new("sh");
    s.env(&mut c);
    let flag = if timings_flag { "--timings" } else { "" };
    c.arg("-c")
        .arg(format!(
            "exec '{CC}' build t.cig -o t.out {flag} 9>\"$FD_OUT\""
        ))
        .env("FD_OUT", &fd_out);
    if let Some(v) = var {
        c.env("CIG_TIMINGS_FD", v);
    }
    let o = run_for(c, 300);
    (o, fs::read_to_string(&fd_out).unwrap())
}

#[cfg(unix)]
#[test]
fn build_phases_on_the_fd() {
    let s = Sandbox::new();
    s.write("t.cig", "exhale 1\n");
    let (o, written) = build_with_fd(&s, Some("9"), true);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));

    // Every line is the v1 format, from cigcompile, one phase each.
    let mut fd_rows: Vec<(String, String)> = Vec::new();
    for l in written.lines() {
        let v: serde_json::Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"));
        assert_eq!(v["v"], 1, "{l}");
        assert_eq!(v["product"], "cigcompile", "{l}");
        let ms = v["ms"].as_f64().expect("ms");
        assert!(ms.is_finite() && ms >= 0.0, "{l}");
        fd_rows.push((v["phase"].as_str().unwrap().to_string(), format!("{ms:.3}")));
    }
    let phases: Vec<&str> = fd_rows.iter().map(|(p, _)| p.as_str()).collect();
    for want in ["read", "check", "bytecode", "assemble", "write"] {
        assert!(phases.contains(&want), "no `{want}` in {phases:?}");
    }
    let mut seen = phases.clone();
    seen.sort();
    seen.dedup();
    assert_eq!(
        seen.len(),
        phases.len(),
        "a phase written twice: {phases:?}"
    );

    // They are the phases `--timings` prints, with the same times.
    let table: Vec<(String, String)> = text(&o.stderr)
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (p, ms) = (w.next()?, w.next()?);
            [
                "read", "index", "check", "pin", "bytecode", "runtime", "assemble", "hash",
                "write", "sbom",
            ]
            .contains(&p)
            .then(|| (p.to_string(), ms.to_string()))
        })
        .collect();
    assert_eq!(
        fd_rows,
        table,
        "the fd and `--timings` disagree:\n{}",
        text(&o.stderr)
    );

    // The descriptor alone is enough (that is how the harness asks): the
    // phases are written and no table is printed.
    let s2 = Sandbox::new();
    s2.write("t.cig", "exhale 1\n");
    let (o, written) = build_with_fd(&s2, Some("9"), false);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(written.lines().count() >= 4, "{written}");
    assert!(!text(&o.stderr).contains("phase"), "{}", text(&o.stderr));

    // Not asked for, or stale: not a byte, and the build is as it was.
    for var in [None, Some("77"), Some("1"), Some("x")] {
        let s3 = Sandbox::new();
        s3.write("t.cig", "exhale 1\n");
        let (o, written) = build_with_fd(&s3, var, false);
        assert_eq!(o.status.code(), Some(0), "{var:?}: {}", text(&o.stderr));
        assert_eq!(written, "", "{var:?}");
        assert!(!text(&o.stderr).contains("\"v\":1") && !text(&o.stdout).contains("\"v\":1"));
    }
}

// ----- the auto gate (otmof-ops/cig-script#339, phases 1 and 3) ------------------

/// `cigcompile --json bench --auto <args>` in the sandbox, its temp folder
/// the sandbox's own. The sandbox sets `CIG_ENGINE=tree`, as every test
/// here does, and names with `CIGCOMPILE_RUNTIME` the runtime given:
/// `--auto` hands neither on.
fn auto(s: &Sandbox, runtime_variable: &Path, args: &[&str]) -> Output {
    auto_by(Path::new(CC), s, runtime_variable, args)
}

/// [`auto`] by another copy of the compiler: a plain build takes the
/// runtime that lies beside it.
fn auto_by(compiler: &Path, s: &Sandbox, runtime_variable: &Path, args: &[&str]) -> Output {
    let tmp = s.path().join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    let mut c = Command::new(compiler);
    s.env(&mut c);
    c.env("TMPDIR", &tmp)
        .env("CIGCOMPILE_RUNTIME", runtime_variable)
        .args(["--json", "bench", "--auto"])
        .args(args);
    run_for(c, 900)
}

fn json_of(o: &Output) -> serde_json::Value {
    serde_json::from_str(text(&o.stdout).trim())
        .unwrap_or_else(|e| panic!("not JSON ({e}):\n{}\n{}", text(&o.stdout), text(&o.stderr)))
}

/// A side of an `--auto` run is its samples or the reason it has none,
/// never a zero and never both. True when it was timed.
fn timed(side: &serde_json::Value, what: &str, runs: usize) -> bool {
    assert!(side["wrong"].is_null(), "{what} is WRONG: {side}");
    match side["absent"].as_str() {
        Some(why) => {
            assert!(!why.trim().is_empty(), "{what} is absent with no reason");
            assert!(side["median_ms"].is_null(), "{what}: {side}");
            false
        }
        None => {
            let samples = side["samples_ms"].as_array().unwrap_or_else(|| {
                panic!("{what} has no samples and no reason: {side}");
            });
            assert_eq!(
                samples.len(),
                runs,
                "{what}: the first round is thrown away"
            );
            assert!(samples
                .iter()
                .all(|x| x.as_f64().is_some_and(|ms| ms > 0.0)));
            assert!(side["median_ms"].as_f64().is_some_and(|ms| ms > 0.0));
            true
        }
    }
}

/// Rows that cover any gap of any side: with them a run fails only on a
/// side that is WRONG or was not timed.
fn every_gap_is_known(s: &Sandbox) -> String {
    let rows: String = ["run", "build", "first"]
        .iter()
        .map(|side| {
            format!("[[gap]]\nside = \"{side}\"\nprogram = \"*\"\ncause = \"a test's row\"\nmost = 100000\n\n")
        })
        .collect();
    s.write("known.toml", &rows);
    "known.toml".to_string()
}

/// A runtime that is cig and is not the one beside the compiler: the real
/// one with a byte more at the end.
fn another_runtime(s: &Sandbox) -> PathBuf {
    let mut bytes = fs::read(RT).unwrap();
    bytes.push(0);
    let p = s.path().join("another/cig");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    p
}

/// A stand-in for `cig`: the real one, but a `run` for which `wrong_when`
/// (a shell test) holds prints a wrong answer.
#[cfg(unix)]
fn stand_in(s: &Sandbox, wrong_when: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = s.path().join("stand-in-cig");
    fs::write(
        &p,
        format!("#!/bin/sh\nif [ \"$1\" = run ] && {wrong_when}; then echo 'a wrong answer'; exit 0; fi\nexec '{RT}' \"$@\"\n"),
    )
    .unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// Every side of two programs, on the cig beside the compiler, with rows
/// that cover every gap: the run passes.
#[test]
#[cfg_attr(
    all(target_os = "linux", not(target_env = "musl")),
    ignore = "a plain build passes over a glibc cig-runtime beside the compiler and would fetch cig's release: run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_times_every_side_on_one_cig_and_passes() {
    let s = Sandbox::new();
    let known = every_gap_is_known(&s);
    // The variable names another cig than the one beside the compiler.
    let other = another_runtime(&s);
    let o = auto(
        &s,
        &other,
        &["--only", "hello,loop", "--runs", "5", "--known", &known],
    );
    let v = json_of(&o);
    let err = text(&o.stderr);
    assert_eq!(v["auto"], true);
    // With no `--settle` a script is given the five runs it takes to have
    // itself compiled and to run once on what was kept.
    assert_eq!(v["settle"], 5);
    assert_eq!(v["settling_warm"], "wait");
    assert_eq!(v["timed_warm"], "off");
    assert_eq!(v["cig"]["which"], "main");
    assert_eq!(v["cig"]["version"], cigscript::VERSION);
    assert_eq!(v["whole"], false);
    let beside = sha(&fs::read(RT).unwrap());
    assert_eq!(v["cig"]["sha256"], beside.as_str());
    // A plain build took the runtime a user's would: the one beside the
    // compiler, and not the one `CIGCOMPILE_RUNTIME` named. So `build` ran
    // on the paths' cig, and is judged.
    assert_eq!(
        v["build_runtime"]["sha256"],
        beside.as_str(),
        "{}",
        v["build_runtime"]
    );
    assert_ne!(
        v["build_runtime"]["sha256"],
        sha(&fs::read(&other).unwrap()).as_str()
    );
    let programs = v["programs"].as_array().unwrap();
    let names: Vec<&str> = programs.iter().filter_map(|p| p["name"].as_str()).collect();
    assert_eq!(names, ["hello", "loop"]);
    // The paths cig has where native code loads: all three.
    let native = NATIVE_HERE;
    for p in programs {
        let name = p["name"].as_str().unwrap();
        let sides = p["sides"].as_object().unwrap();
        let mut has: Vec<&str> = sides.keys().map(String::as_str).collect();
        has.sort_unstable();
        assert_eq!(
            has,
            ["build", "bytecode", "compiled", "run", "warmed"],
            "{name}"
        );
        for (side, got) in sides {
            let was_timed = timed(got, &format!("{name} ({side})"), 5);
            let any_cig_can = matches!(side.as_str(), "bytecode" | "run" | "build");
            assert!(
                was_timed || !(any_cig_can || native),
                "{name} ({side}) was not timed: {got}\n{err}"
            );
        }
        assert!(p["best"].is_string(), "{name} has a best path");
        assert!(
            p["not_judged"].as_object().unwrap().is_empty(),
            "{name}: {}",
            p["not_judged"]
        );
        // `run` was a user's run: the sandbox's `CIG_ENGINE=tree` did not
        // reach it, so after its settling runs every timed one was on the VM.
        let engine = p["notes"]["run"].as_str().unwrap_or_default();
        assert!(
            engine.contains("\"engine\":\"vm\"") && engine.contains("in 5 of its 5 timed runs"),
            "{name}: {engine}"
        );
        assert!(
            !engine.contains("NOT ALL ON ONE ENGINE"),
            "{name}: {engine}"
        );
        assert!(
            matches!(p["stage"].as_str(), Some("a" | "b" | "c")),
            "{name}: {}",
            p["stage"]
        );
        // `warmed` is a path where `cig cherry warm` warmed something, and
        // is shown as no path where it found nothing.
        if let Some(said) = p["notes"]["warmed"].as_str() {
            assert_eq!(
                said.starts_with("warmed "),
                p["no_path"]["warmed"].is_null(),
                "{name}: {said}: {}",
                p["no_path"]
            );
        }
    }
    if native {
        // `hello` has no loop and no function: there is nothing to warm.
        assert_eq!(
            programs[0]["no_path"]["warmed"], "`cig cherry warm` found nothing to warm",
            "{}",
            programs[0]["notes"]
        );
    }
    // What `run` was timed with, as cig says. `hello` is timed as it was:
    // its runs keep no profile, and no compiler is asked.
    assert_eq!(
        programs[0]["self_warmed"]["state"], "not-asked",
        "{}",
        programs[0]["self_warmed"]
    );
    assert_eq!(programs[0]["self_warmed"]["native"], false);
    assert_eq!(programs[0]["self_warmed"]["entries_after"], 0);
    if native {
        // `loop` is hot: its first run had it compiled, and every timed
        // run found that native code in the side's own tin.
        let warmed = &programs[1]["self_warmed"];
        assert_eq!(warmed["state"], "native", "{warmed}\n{err}");
        assert_eq!(warmed["native"], true);
        assert_eq!(warmed["entries_before"], 1, "{warmed}");
        assert_eq!(warmed["entries_after"], 1, "{warmed}");
        assert_eq!(v["self_warmed"]["native"], serde_json::json!(["loop"]));
        assert_eq!(v["self_warmed"]["not-asked"], serde_json::json!(["hello"]));
        assert!(
            err.contains("`run` was timed with native code its own runs had compiled on 1 of 2 programs (loop)"),
            "{err}"
        );
        assert!(
            err.contains("- run: timed with native code of its own: its home's tin kept 1 entry before its timed runs and after them (loop)"),
            "{err}"
        );
    }
    assert!(
        err.contains("- run: no compiler was asked: its runs kept no profile (hello)"),
        "{err}"
    );
    if native {
        let looped = &programs[1];
        assert_eq!(
            looped["notes"]["compiled"], "a stage c program",
            "{}",
            looped["notes"]
        );
        assert!(
            looped["notes"]["warmed"]
                .as_str()
                .unwrap()
                .starts_with("warmed loop.cig"),
            "{}",
            looped["notes"]
        );
        assert!(looped["no_path"].as_object().unwrap().is_empty());
        // A build with no flag makes the stage `--stage c` does.
        assert_eq!(looped["stage"], "c");
    }
    // Both are among the shortest of the run, so both are run once.
    let first = v["first"].as_array().unwrap();
    assert_eq!(first.len(), 2, "{first:?}");
    for p in first {
        let name = p["name"].as_str().unwrap();
        for side in ["first", "first-vm"] {
            assert!(
                timed(&p["sides"][side], &format!("{name} ({side})"), 5),
                "{name} ({side})\n{err}"
            );
        }
    }
    // Every user side is decided.
    let lines = v["gate"]["lines"].as_array().unwrap();
    let decided: Vec<(&str, &str)> = lines
        .iter()
        .map(|l| (l["program"].as_str().unwrap(), l["side"].as_str().unwrap()))
        .collect();
    for want in [
        ("hello", "run"),
        ("hello", "build"),
        ("loop", "run"),
        ("loop", "build"),
    ] {
        assert!(decided.contains(&want), "{want:?} in {decided:?}");
    }
    assert_eq!(decided.iter().filter(|d| d.1 == "first").count(), 2);
    for l in lines {
        let verdict = l["verdict"].as_str().unwrap();
        assert!(
            ["held", "not significant", "known"].contains(&verdict),
            "{l}"
        );
        assert!(l["held_to"].is_string() && l["ratio"].is_number(), "{l}");
    }
    // With a row for every gap nothing fails, and the run says so with 0.
    assert_eq!(v["gate"]["failures"].as_array().unwrap().len(), 0, "{err}");
    assert_eq!(v["gate"]["undecided"], false);
    assert_eq!(o.status.code(), Some(0), "{err}");
    // The report is beside the JSON, on standard error.
    assert!(
        err.contains(&format!(
            "cigcompile bench --auto, cig {} (main), ",
            cigscript::VERSION
        )),
        "{err}"
    );
    assert!(err.contains("bytecode ms"), "{err}");
    assert!(err.contains("warmed itself"), "{err}");
    assert!(
        err.contains("settle: 5 runs of `cig run` before `run` is timed, each with CIG_WARM=wait"),
        "{err}"
    );
    assert!(
        err.contains("cig-cherry in that side's home, as in `warmed`'s"),
        "{err}"
    );
    assert!(
        err.contains("every timed run, of every side, and the run that keeps the module for `bytecode` and `warmed`, has CIG_WARM=off: none starts a compiler"),
        "{err}"
    );
    assert!(err.contains("the auto gate passes"), "{err}");
    // Nothing is left in the temp folder.
    let left: Vec<_> = fs::read_dir(s.path().join("tmp")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A cig that reads another bytecode than this compiler writes, as cig's
/// release does while the pin is ahead of it: a plain build is a stage `a`
/// program there, whatever a faster path would give. It is timed, shown
/// with why, and not judged, and no row is asked for.
#[cfg(unix)]
#[test]
#[cfg_attr(
    all(target_os = "linux", not(target_env = "musl")),
    ignore = "a plain build passes over a glibc cig-runtime beside the compiler and would fetch cig's release: run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_sets_a_build_aside_whose_runtime_reads_another_bytecode() {
    use std::os::unix::fs::PermissionsExt;
    let s = Sandbox::new();
    let ours = cigscript::cig_bytecode::FORMAT_VERSION;
    let mut bytes = fs::read(RT).unwrap();
    let mark = format!("\0cig-runtime-bytecode={ours}\0");
    let at = bytes
        .windows(mark.len())
        .position(|w| w == mark.as_bytes())
        .expect("this build's runtime says the bytecode it reads");
    bytes[at + mark.len() - 2] -= 1;
    let pair = s.path().join("pair");
    fs::create_dir(&pair).unwrap();
    let other = pair.join("cig-runtime");
    fs::write(&other, &bytes).unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o755)).unwrap();
    let compiler = pair.join("cigcompile");
    fs::copy(CC, &compiler).unwrap();
    // Every gap of the paths is known, and none of the build.
    let known = s.path().join("known.toml");
    let rows: String = ["run", "first"]
        .map(|side| format!("[[gap]]\nside = \"{side}\"\nprogram = \"loop\"\nmost = 1000\ncause = \"a test\"\n\n"))
        .concat();
    fs::write(&known, rows).unwrap();
    let o = auto_by(
        &compiler,
        &s,
        &other,
        &[
            "--only",
            "loop",
            "--runs",
            "5",
            "--known",
            known.to_str().unwrap(),
            "--cig",
            other.to_str().unwrap(),
        ],
    );
    let err = text(&o.stderr);
    let v = json_of(&o);
    let p = &v["programs"][0];
    assert_eq!(p["stage"], "a", "{err}");
    assert!(timed(&p["sides"]["build"], "loop (build)", 5), "{err}");
    let why = p["not_judged"]["build"].as_str().unwrap_or_default();
    assert!(
        why.contains(&format!(
            "reads bytecode {}, and this cigcompile writes {ours}",
            ours - 1
        )),
        "{}\n{err}",
        p["not_judged"]
    );
    let build = v["gate"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["side"] == "build")
        .unwrap();
    assert_eq!(build["verdict"], "not judged", "{build}");
    assert_eq!(o.status.code(), Some(0), "{err}");
}

/// A path that prints a wrong answer fails the run by itself: here the
/// stand-in is wrong only where `CIG_NATIVE=0` is set, which is the
/// `bytecode` side's timed runs, and every gap has a row.
#[cfg(unix)]
#[test]
#[cfg_attr(
    all(target_os = "linux", not(target_env = "musl")),
    ignore = "a plain build passes over a glibc cig-runtime beside the compiler and would fetch cig's release: run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_fails_on_a_wrong_path_alone() {
    let s = Sandbox::new();
    let known = every_gap_is_known(&s);
    let cig = stand_in(&s, "[ \"${CIG_NATIVE:-}\" = 0 ]");
    let o = auto(
        &s,
        Path::new(RT),
        &[
            "--only",
            "loop",
            "--runs",
            "5",
            "--known",
            &known,
            "--cig",
            cig.to_str().unwrap(),
        ],
    );
    let err = text(&o.stderr);
    let v = json_of(&o);
    let p = &v["programs"][0];
    let why = p["sides"]["bytecode"]["wrong"].as_str().unwrap_or_else(|| {
        panic!("bytecode is not WRONG: {}\n{err}", p["sides"]["bytecode"]);
    });
    assert!(
        why.starts_with("run 0 printed") && why.contains("a wrong answer"),
        "{why}"
    );
    assert!(p["sides"]["bytecode"]["samples_ms"].is_null());
    assert!(err.contains("bench: loop (bytecode) is WRONG: "), "{err}");
    // The stand-in is neither the cig beside the compiler nor the release.
    assert_eq!(v["cig"]["which"], "other");
    // `run` was timed and has its samples: nothing of it is wrong.
    assert!(timed(&p["sides"]["run"], "loop (run)", 5), "{err}");
    // A plain build took the cig beside the compiler, which is not the
    // stand-in: it is timed, shown and not judged.
    assert!(timed(&p["sides"]["build"], "loop (build)", 5), "{err}");
    assert!(
        p["not_judged"]["build"]
            .as_str()
            .is_some_and(|w| w.contains("and the paths ran on sha256")),
        "{}",
        p["not_judged"]
    );
    let build = v["gate"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["side"] == "build")
        .unwrap();
    assert_eq!(build["verdict"], "not judged", "{build}");
    assert!(err.contains("ANOTHER cig than the paths ran on"), "{err}");
    if NATIVE_HERE {
        // `warmed` is a path here, so `run` has something to be held to
        // and the gate itself fails nothing: the exit is the WRONG side's.
        assert_eq!(
            v["gate"]["failures"].as_array().unwrap().len(),
            0,
            "{}",
            v["gate"]["failures"]
        );
    }
    assert_eq!(o.status.code(), Some(1), "{err}");
}

/// A stand-in for `cig` whose every `run` prints a wrong answer: each side
/// that runs it is WRONG before anything is timed, and the run fails.
#[cfg(unix)]
#[test]
#[cfg_attr(
    all(target_os = "linux", not(target_env = "musl")),
    ignore = "a plain build passes over a glibc cig-runtime beside the compiler and would fetch cig's release: run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_fails_on_a_wrong_answer() {
    let s = Sandbox::new();
    let cig = stand_in(&s, "true");
    let o = auto(
        &s,
        Path::new(RT),
        &[
            "--only",
            "hello",
            "--runs",
            "5",
            "--cig",
            cig.to_str().unwrap(),
        ],
    );
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{err}");
    let v = json_of(&o);
    let sides = &v["programs"][0]["sides"];
    for side in ["bytecode", "warmed", "run"] {
        let why = sides[side]["wrong"].as_str().unwrap_or_else(|| {
            panic!("{side} is not WRONG: {}", sides[side]);
        });
        assert!(why.contains("a wrong answer"), "{side}: {why}");
        assert!(sides[side]["median_ms"].is_null(), "{side} has a time");
        assert!(sides[side]["samples_ms"].is_null(), "{side} has samples");
        assert!(
            err.contains(&format!("bench: hello ({side}) is WRONG: ")),
            "{side}: {err}"
        );
    }
    assert!(
        sides["run"]["wrong"]
            .as_str()
            .unwrap()
            .starts_with("settling run 1 printed"),
        "{}",
        sides["run"]
    );
    // A stand-in is no runtime: there is no stage c program to build on it.
    assert!(
        sides["compiled"]["absent"]
            .as_str()
            .unwrap()
            .contains("runs no stage c program"),
        "{}",
        sides["compiled"]
    );
    // With nothing timed there is no shortest program to run once.
    assert_eq!(v["first"].as_array().unwrap().len(), 0);
    let failures = text(&serde_json::to_vec(&v["gate"]["failures"]).unwrap());
    assert!(
        failures.contains("hello (run) was not timed: WRONG: "),
        "{failures}"
    );
}

/// A stand-in for `cig` that writes down how it was started: each start
/// appends its first word, the side whose home it was given (the home's
/// last folder: `run`, `warmed`, `bytecode`, or `home` for a run once) and
/// what `CIG_WARM` was, to `log`. `before` is shell that runs after the
/// line is written and before the real cig is started in its place.
#[cfg(unix)]
fn logging_cig(s: &Sandbox, log: &Path, before: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = s.path().join("logging-cig");
    fs::write(
        &p,
        format!(
            "#!/bin/sh\nprintf '%s home=%s warm=%s\\n' \"$1\" \"${{HOME##*/}}\" \"${{CIG_WARM-unset}}\" >> '{}'\n{before}\nexec '{RT}' \"$@\"\n",
            log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// `bench --auto --only loop --runs 3` on a stand-in `cig`, with a row for
/// every gap. `CIG_INTERNAL_WARM_LOG` names the stand-in's own log: the
/// process a run starts to have its script compiled (`cig cherry __warm`)
/// appends `started` there when it starts and `ended <what came of it>`
/// when it ends, so the log holds every start of a compiler between the
/// runs it happened between. The caller's `CIG_WARM` is set to a word
/// that would make every run wait, and must reach no side.
#[cfg(unix)]
fn auto_on_loop(s: &Sandbox, cig: &Path, log: &Path, more: &[&str]) -> Output {
    let known = every_gap_is_known(s);
    let tmp = s.path().join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    let mut c = Command::new(CC);
    s.env(&mut c);
    c.env("TMPDIR", &tmp)
        .env("CIG_INTERNAL_WARM_LOG", log)
        .env("CIG_WARM", "wait")
        .args(["--json", "bench", "--auto", "--only", "loop", "--runs", "3"])
        .args(["--known", &known, "--cig", cig.to_str().unwrap()])
        .args(more);
    run_for(c, 900)
}

/// Where these tests hold a side to native code, and a run to having its
/// script compiled: Linux and macOS, on x86-64 and aarch64. (Windows on
/// x86-64 has both too. Most tests here need a stand-in that is a line of
/// shell.)
const NATIVE_HERE: bool = cfg!(all(
    any(target_os = "linux", target_os = "macos"),
    any(target_arch = "x86_64", target_arch = "aarch64")
));

/// The `run` side settles until the script has warmed itself: its five
/// settling runs are told to wait for the compiler they start, the first
/// starts it while it runs (it lasts long enough), and it has ended before
/// the second starts. If those five haven't decided whether that code is
/// faster, its runs go on, told the same, until they have. Every other
/// run of every side is told to start none, and the caller's own
/// `CIG_WARM` reaches no run.
#[cfg(unix)]
#[test]
#[cfg_attr(
    all(target_os = "linux", not(target_env = "musl")),
    ignore = "a plain build passes over a glibc cig-runtime beside the compiler and would fetch cig's release: run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_settles_run_until_the_script_has_warmed_itself() {
    let s = Sandbox::new();
    let log = s.path().join("starts.log");
    let cig = logging_cig(&s, &log, "");
    let o = auto_on_loop(&s, &cig, &log, &[]);
    let err = text(&o.stderr);
    let v = json_of(&o);
    assert_eq!(o.status.code(), Some(0), "{err}");
    let starts = fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = starts.lines().collect();
    // The `run` side's own runs, in order: five that settle, those that
    // decide where the five haven't, then one round that is thrown away and
    // three that are timed.
    let deciding = v["programs"][0]["deciding_runs"].as_u64().unwrap() as usize;
    if NATIVE_HERE {
        assert!(deciding < 100, "not decided after {deciding}: {err}");
    } else {
        assert_eq!(deciding, 0, "{err}");
    }
    let of_run: Vec<(usize, &str)> = lines
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, l)| l.starts_with("run home=run "))
        .collect();
    let said: Vec<&str> = of_run.iter().map(|(_, l)| *l).collect();
    let mut want = vec!["run home=run warm=wait"; 5 + deciding];
    want.extend(["run home=run warm=off"; 4]);
    assert_eq!(said, want, "{starts}");
    // No other side's run starts a compiler: not the first, which keeps the
    // side's module and is not timed, and none that is timed. The caller's
    // `CIG_WARM` reached none of them.
    for side in ["bytecode", "warmed", "home"] {
        let runs: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|l| l.starts_with(&format!("run home={side} ")))
            .collect();
        assert!(!runs.is_empty(), "{side}: {starts}");
        for (i, l) in runs.iter().enumerate() {
            assert!(
                l.ends_with("warm=off"),
                "{side}, run {}: {l}\n{starts}",
                i + 1
            );
        }
    }
    if NATIVE_HERE {
        // One compiler was started in the whole run: by the first
        // settling run, which waited for it.
        let started: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| **l == "started")
            .map(|(i, _)| i)
            .collect();
        assert_eq!(started.len(), 1, "{starts}");
        assert!(
            of_run[0].0 < started[0] && started[0] < of_run[1].0,
            "{starts}"
        );
        assert_eq!(lines[started[0] + 1], "ended Kept", "{starts}");
        let warmed = &v["programs"][0]["self_warmed"];
        assert_eq!(warmed["state"], "native", "{warmed}\n{err}");
        assert_eq!(v["self_warmed"]["native"], serde_json::json!(["loop"]));
    }
    assert!(timed(&v["programs"][0]["sides"]["run"], "loop (run)", 3));
}

/// No timed run starts a process: with one settling run that has asked
/// nobody, the first timed run is the one that agrees with the kept
/// profile and would ask a compiler, and it is told to start none. So
/// nothing is compiled, and the report says what was timed: a profile is
/// kept, no compiler was asked, and no native code is kept.
///
/// A settling run that lasts as long as this one's asks while it runs. The
/// stand-in tells it not to, which leaves what a short run leaves.
#[cfg(unix)]
#[test]
#[cfg_attr(
    all(target_os = "linux", not(target_env = "musl")),
    ignore = "a plain build passes over a glibc cig-runtime beside the compiler and would fetch cig's release: run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_timed_runs_start_no_compiler() {
    let s = Sandbox::new();
    let log = s.path().join("starts.log");
    let cig = logging_cig(
        &s,
        &log,
        "if [ \"${CIG_WARM-}\" = wait ]; then CIG_WARM=off; export CIG_WARM; fi",
    );
    let o = auto_on_loop(&s, &cig, &log, &["--settle", "1"]);
    let err = text(&o.stderr);
    let v = json_of(&o);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert_eq!(v["settle"], 1);
    let starts = fs::read_to_string(&log).unwrap();
    // What happened first, then what each run was told.
    assert!(
        !starts.lines().any(|l| l == "started"),
        "a compiler was started:\n{starts}"
    );
    let said: Vec<&str> = starts
        .lines()
        .filter(|l| l.starts_with("run home=run "))
        .collect();
    let mut want = vec!["run home=run warm=wait"; 1];
    want.extend(["run home=run warm=off"; 4]);
    assert_eq!(said, want, "{starts}");
    let p = &v["programs"][0];
    assert!(timed(&p["sides"]["run"], "loop (run)", 3), "{err}");
    let warmed = &p["self_warmed"];
    assert_eq!(warmed["native"], false, "{warmed}");
    assert_eq!(warmed["entries_before"], 0, "{warmed}");
    assert_eq!(warmed["entries_after"], 0, "{warmed}");
    assert!(v["self_warmed"]["native"].is_null(), "{}", v["self_warmed"]);
    if NATIVE_HERE {
        assert_eq!(warmed["state"], "not-asked", "{warmed}");
        assert!(
            warmed["said"].as_str().unwrap().starts_with(
                "no compiler was asked: its runs kept a profile that no compiler has judged"
            ),
            "{warmed}"
        );
    }
    // What the report says is true of the one run it was given.
    assert!(
        err.contains("settle: 1 run of `cig run` before `run` is timed"),
        "{err}"
    );
    assert!(
        err.contains(
            "`run` was timed with native code its own runs had compiled on 0 of 1 program,"
        ),
        "{err}"
    );
}

/// The count of the programs that warmed themselves is of the state that
/// was timed. Here the settling runs leave native code in the side's tin,
/// and the stand-in takes it away as the first timed run starts: the
/// report counts no program as warmed, and says what was kept changed.
#[cfg(unix)]
#[test]
#[cfg_attr(
    any(
        all(target_os = "linux", not(target_env = "musl")),
        not(all(
            any(target_os = "linux", target_os = "macos"),
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))
    ),
    ignore = "needs native code (Linux or macOS on x86-64 or aarch64) and a runtime beside the compiler a plain build takes: on Linux run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_counts_the_state_that_was_timed() {
    let s = Sandbox::new();
    let log = s.path().join("starts.log");
    let cig = logging_cig(
        &s,
        &log,
        "if [ \"$1\" = run ] && [ \"${HOME##*/}\" = run ] && [ \"${CIG_WARM-}\" = off ]; then rm -rf \"$CIGSCRIPT_HOME/tin/native\"; fi",
    );
    let o = auto_on_loop(&s, &cig, &log, &[]);
    let err = text(&o.stderr);
    let v = json_of(&o);
    assert_eq!(o.status.code(), Some(0), "{err}");
    // The settling runs did have the script compiled.
    let starts = fs::read_to_string(&log).unwrap();
    assert!(starts.lines().any(|l| l == "ended Kept"), "{starts}");
    let p = &v["programs"][0];
    assert!(timed(&p["sides"]["run"], "loop (run)", 3), "{err}");
    let warmed = &p["self_warmed"];
    assert_eq!(warmed["state"], "changed", "{warmed}");
    assert_eq!(warmed["native"], false, "{warmed}");
    assert_eq!(warmed["entries_before"], 1, "{warmed}");
    assert_eq!(warmed["entries_after"], 0, "{warmed}");
    assert!(v["self_warmed"]["native"].is_null(), "{}", v["self_warmed"]);
    assert_eq!(v["self_warmed"]["changed"], serde_json::json!(["loop"]));
    assert!(
        err.contains(
            "`run` was timed with native code its own runs had compiled on 0 of 1 program,"
        ),
        "{err}"
    );
    assert!(
        err.contains("what was kept CHANGED while it was timed on 1 (loop)"),
        "{err}"
    );
}

/// A cig that knows nothing of `warm`, as cig 1.25.0 is: it ignores
/// `CIG_WARM`, samples nothing, its `tin` counts no native code and it has
/// no `__feedback` command. The stand-in is the real cig made to answer
/// so. It is driven without an error: `run` is timed, and the report says
/// this cig does not say what it was timed with.
#[cfg(unix)]
#[test]
#[cfg_attr(
    all(target_os = "linux", not(target_env = "musl")),
    ignore = "a plain build passes over a glibc cig-runtime beside the compiler and would fetch cig's release: run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_drives_a_cig_that_knows_no_warm() {
    let s = Sandbox::new();
    let log = s.path().join("starts.log");
    let cig = logging_cig(
        &s,
        &log,
        &format!(
            "export CIG_WARM=off CIG_PROFILE=off\nif [ \"$1\" = __feedback ]; then echo \"error: unrecognized subcommand '__feedback'\" >&2; exit 3; fi\nif [ \"$1\" = --json ] && [ \"$2\" = tin ]; then '{RT}' \"$@\" | sed -e 's/,\"native\":[0-9]*,\"native_bytes\":[0-9]*//' -e 's/,\"profiles\":[0-9]*,\"profiles_bytes\":[0-9]*//'; exit 0; fi"
        ),
    );
    let o = auto_on_loop(&s, &cig, &log, &[]);
    let err = text(&o.stderr);
    let v = json_of(&o);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(!err.contains("WRONG"), "{err}");
    let p = &v["programs"][0];
    assert!(timed(&p["sides"]["run"], "loop (run)", 3), "{err}");
    assert!(
        timed(&p["sides"]["bytecode"], "loop (bytecode)", 3),
        "{err}"
    );
    let warmed = &p["self_warmed"];
    assert_eq!(warmed["state"], "unsaid", "{warmed}");
    assert_eq!(warmed["native"], false, "{warmed}");
    assert!(warmed["entries_after"].is_null(), "{warmed}");
    assert!(
        err.contains("- run: this cig does not say: its `cig --json tin` does not count the native code a home keeps (loop)"),
        "{err}"
    );
    assert!(
        err.contains(
            "`run` was timed with native code its own runs had compiled on 0 of 1 program,"
        ),
        "{err}"
    );
    // It was asked, and it started no compiler.
    let starts = fs::read_to_string(&log).unwrap();
    assert!(
        starts.lines().any(|l| l.starts_with("--json home=run ")),
        "{starts}"
    );
    assert!(!starts.lines().any(|l| l == "started"), "{starts}");
}

/// A program under another path: the same file where the folder is on the
/// same disk, and a copy where it is not.
#[cfg(unix)]
fn the_same_program_at(from: &Path, to: &Path) {
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    if fs::hard_link(from, to).is_err() {
        fs::copy(from, to).unwrap();
    }
}

/// `cig-cherry` is put in the `run` side's own home, as in `warmed`'s. A
/// run that has its script compiled starts only a compiler in one of
/// cig's own places: beside the running `cig`, and its home's `bin`. Here
/// the cig is in a folder with nothing beside it, as a fetched release
/// is, so the one in the side's home is the only one there is.
#[cfg(unix)]
#[test]
#[cfg_attr(
    any(
        all(target_os = "linux", not(target_env = "musl")),
        not(all(
            any(target_os = "linux", target_os = "macos"),
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))
    ),
    ignore = "needs native code (Linux or macOS on x86-64 or aarch64) and a runtime beside the compiler a plain build takes: on Linux run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_puts_cig_cherry_in_the_run_sides_home() {
    let s = Sandbox::new();
    let known = every_gap_is_known(&s);
    let cig = s.path().join("elsewhere/cig");
    the_same_program_at(Path::new(RT), &cig);
    let o = auto(
        &s,
        Path::new(RT),
        &[
            "--only",
            "loop",
            "--runs",
            "3",
            "--known",
            &known,
            "--cig",
            cig.to_str().unwrap(),
        ],
    );
    let err = text(&o.stderr);
    let v = json_of(&o);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert_eq!(v["cig"]["which"], "other");
    let warmed = &v["programs"][0]["self_warmed"];
    assert_eq!(warmed["state"], "native", "{warmed}\n{err}");
    assert_eq!(v["self_warmed"]["native"], serde_json::json!(["loop"]));
}

/// With no `cig-cherry` beside the compiler the `run` side runs all the
/// same: `warmed` is absent, `run` is timed on what its runs left, and the
/// report says that none was put in its home.
#[cfg(unix)]
#[test]
#[cfg_attr(
    all(target_os = "linux", not(target_env = "musl")),
    ignore = "a plain build passes over a glibc cig-runtime beside the compiler and would fetch cig's release: run with --target x86_64-unknown-linux-musl (auto-gate.yml does)"
)]
fn auto_runs_the_run_side_without_cig_cherry() {
    let s = Sandbox::new();
    let known = every_gap_is_known(&s);
    // The compiler and its runtime in a folder of their own, with no
    // `cig-cherry` beside them: the same files under another name where
    // the folder is on the same disk, and copies where it is not.
    let alone = s.path().join("alone");
    for (from, name) in [(CC, "cigcompile"), (RT, "cig-runtime")] {
        the_same_program_at(Path::new(from), &alone.join(name));
    }
    let tmp = s.path().join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    let mut c = Command::new(alone.join("cigcompile"));
    s.env(&mut c);
    c.env("TMPDIR", &tmp)
        .args(["--json", "bench", "--auto", "--only", "loop", "--runs", "3"])
        .args(["--known", &known]);
    let o = run_for(c, 900);
    let err = text(&o.stderr);
    let v = json_of(&o);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert_eq!(v["cig"]["which"], "main");
    assert!(v["cig_cherry"].is_null(), "{}", v["cig_cherry"]);
    let p = &v["programs"][0];
    let absent = p["sides"]["warmed"]["absent"].as_str().unwrap_or_default();
    assert!(
        absent.starts_with("no cig-cherry beside this cigcompile ("),
        "{}",
        p["sides"]["warmed"]
    );
    assert!(timed(&p["sides"]["run"], "loop (run)", 3), "{err}");
    let warmed = &p["self_warmed"];
    assert_eq!(warmed["native"], false, "{warmed}");
    assert_eq!(warmed["entries_after"], 0, "{warmed}");
    assert_eq!(warmed["state"], "not-asked", "{warmed}");
    assert!(
        err.contains(
            "no cig-cherry put in that side's home: no cig-cherry beside this cigcompile ("
        ),
        "{err}"
    );
    assert!(
        err.contains("cig-cherry: none beside this cigcompile"),
        "{err}"
    );
    assert!(
        err.contains(
            "`run` was timed with native code its own runs had compiled on 0 of 1 program,"
        ),
        "{err}"
    );
}

/// The known gaps and the run before are read before anything runs, and a
/// file that cannot be read as written is a usage error, never a pass.
#[test]
fn auto_refuses_files_it_cannot_read() {
    let s = Sandbox::new();
    let row = "[[gap]]\nside = \"run\"\nprogram = \"*\"\ncause = \"c\"\n";
    s.write("twice.toml", &format!("{row}most = 2\n\n{row}most = 3\n"));
    s.write("low.toml", &format!("{row}most = 1.01\n"));
    s.write("key.toml", &format!("{row}most = 2\nwhy = \"x\"\n"));
    s.write(
        "version.toml",
        &format!("{row}most = 2\nversion = \"next\"\n"),
    );
    s.write("stage.toml", &format!("{row}most = 2\nstage = \"b\"\n"));
    for (file, says) in [
        ("twice.toml", "twice.toml: row 2 is row 1 again"),
        ("low.toml", "low.toml: row 1: `most` is 1.01, under 1.05"),
        ("key.toml", "key.toml: row 1: unknown key `why`"),
        (
            "version.toml",
            "version.toml: row 1: `version` is `next`, not a cig version",
        ),
        (
            "stage.toml",
            "stage.toml: row 1: `stage` is the stage a build made, and the row is `run`'s",
        ),
        ("none.toml", "--known none.toml: "),
    ] {
        let o = auto(&s, Path::new(RT), &["--only", "hello", "--known", file]);
        assert_eq!(o.status.code(), Some(3), "{file}: {}", text(&o.stderr));
        assert!(
            text(&o.stderr).contains(says),
            "{file}: {}",
            text(&o.stderr)
        );
        assert_eq!(text(&o.stdout), "", "{file}: nothing was run");
    }
    // The run before is an `--auto --json` file, or the run is not made.
    s.write("ok.toml", "");
    s.write("bench.json", "{\"programs\": []}\n");
    s.write("words.json", "not json\n");
    for (file, says) in [
        (
            "bench.json",
            "--against bench.json: not bench --auto --json output",
        ),
        (
            "words.json",
            "--against words.json: not bench --auto --json output",
        ),
        ("no.json", "--against no.json: "),
    ] {
        let o = auto(
            &s,
            Path::new(RT),
            &["--only", "hello", "--known", "ok.toml", "--against", file],
        );
        assert_eq!(o.status.code(), Some(3), "{file}: {}", text(&o.stderr));
        assert!(
            text(&o.stderr).contains(says),
            "{file}: {}",
            text(&o.stderr)
        );
        assert_eq!(text(&o.stdout), "", "{file}: nothing was run");
    }
    // `--settle` and `--known` are `--auto`'s.
    let o = s.cc(&["bench", "--settle", "2"]);
    assert_ne!(o.status.code(), Some(0));
    let help = text(&s.cc(&["bench", "--help"]).stdout);
    for flag in ["--auto", "--settle", "--known"] {
        assert!(help.contains(flag), "{flag} is not in bench --help");
    }
}
