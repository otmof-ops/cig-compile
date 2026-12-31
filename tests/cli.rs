// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! cigcompile end to end, with the `cig-runtime` this build made as the
//! runtime (and, run as `cig-runtime run`, as the interpreter the programs
//! are compared with).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const RT: &str = env!("CARGO_BIN_EXE_cig-runtime");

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

    fn env(&self, c: &mut Command) {
        c.current_dir(self.path())
            .env("CIGSCRIPT_HOME", self.path().join("home"))
            .env("NO_COLOR", "1")
            .env("CIG_SEAL_KEY", "file")
            .env("CIG_ENGINE", "tree")
            .env("CIG_DOCTOR", "0")
            .env("CIG_REPORTS", "never")
            .env("CIG_INTERNAL_TRACKER_DIR", self.path().join("tracker"))
            .env("CIG_UPDATE_MANIFEST", self.path().join("no-releases.json"))
            .env("CIGCOMPILE_RUNTIME", RT)
            // Never the network from a test: a runtime not here is an error.
            .env("CIGCOMPILE_OFFLINE", "1")
            .env_remove("CI");
    }

    fn cc(&self, args: &[&str]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
        self.env(&mut c);
        c.args(args).output().expect("run cigcompile")
    }

    fn cig(&self, args: &[&str]) -> Output {
        let mut c = Command::new(RT);
        self.env(&mut c);
        c.args(args).output().expect("run cig")
    }

    fn prog(&self, exe: &str, args: &[&str]) -> Output {
        let mut c = Command::new(self.path().join(exe));
        self.env(&mut c);
        c.args(args);
        // ETXTBSY: another test's fork can still hold a program just
        // written open for writing, between its fork and its exec.
        for _ in 0..80 {
            match c.output() {
                Err(e) if cfg!(unix) && e.raw_os_error() == Some(26) => {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                other => return other.expect("run the program"),
            }
        }
        c.output().expect("run the program")
    }

    fn exe(&self, name: &str) -> PathBuf {
        self.path()
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).to_string()
}

fn ok(o: &Output) -> String {
    assert!(
        o.status.success(),
        "exit {:?}\nstdout:\n{}\nstderr:\n{}",
        o.status.code(),
        text(&o.stdout),
        text(&o.stderr)
    );
    text(&o.stdout)
}

fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

#[test]
fn a_script_compiles_and_the_program_says_what_cig_run_says() {
    let s = Sandbox::new();
    s.write(
        "hello.cig",
        "stick name = args.get(0, \"world\")\nexhale \"hello, ${name}\"\n",
    );
    let out = ok(&s.cc(&["build", "hello.cig"]));
    assert!(out.contains("compiled hello.cig -> hello"), "{out}");
    assert!(s.exe("hello").is_file());
    let p = s.prog(&exe_name("hello"), &["you"]);
    let c = s.cig(&["run", "hello.cig", "--", "you"]);
    assert_eq!(text(&p.stdout), "hello, you\n");
    assert_eq!(text(&p.stdout), text(&c.stdout));
    assert_eq!(p.status.code(), c.status.code());
}

#[test]
fn a_rebuild_that_changes_nothing_touches_nothing_and_builds_are_reproducible() {
    let s = Sandbox::new();
    s.write("a.cig", "exhale \"a\"\n");
    ok(&s.cc(&["build", "a.cig"]));
    let first = fs::read(s.exe("a")).unwrap();
    let mtime = fs::metadata(s.exe("a")).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    let again = ok(&s.cc(&["build", "a.cig"]));
    assert!(again.contains("up to date"), "{again}");
    assert_eq!(fs::metadata(s.exe("a")).unwrap().modified().unwrap(), mtime);
    // Another output path, the same bytes.
    ok(&s.cc(&["build", "a.cig", "-o", &exe_name("other")]));
    assert_eq!(fs::read(s.exe("other")).unwrap(), first);
    // A changed script is a new program.
    s.write("a.cig", "exhale \"b\"\n");
    assert!(ok(&s.cc(&["build", "a.cig"])).contains("compiled"));
    assert_eq!(text(&s.prog(&exe_name("a"), &[]).stdout), "b\n");
}

#[test]
fn a_script_that_does_not_check_builds_nothing_and_exits_like_cig_check() {
    let s = Sandbox::new();
    s.write("bad.cig", "exhale nope_not_declared\n");
    let o = s.cc(&["build", "bad.cig"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o.stderr));
    let err = text(&o.stderr);
    assert!(err.contains("bad.cig:1:"), "{err}");
    assert!(
        !s.exe("bad").exists(),
        "a program was written from a script that does not check"
    );
    let c = s.cig(&["check", "bad.cig"]);
    assert_eq!(c.status.code(), Some(2));
}

#[test]
fn what_cannot_be_built_says_its_code() {
    let s = Sandbox::new();
    s.write("x.cig", "exhale 1\n");
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["build", "missing.cig"], "E1000"),
        (
            vec!["build", "x.cig", "--target", "sparc-sun-solaris"],
            "E1006",
        ),
        (vec!["build", "x.cig", "--runtime", "x.cig"], "E1002"),
    ];
    for (args, code) in cases {
        let o = s.cc(&args);
        assert_eq!(o.status.code(), Some(3), "{args:?}: {}", text(&o.stderr));
        assert!(
            text(&o.stderr).contains(code),
            "{args:?}: {}",
            text(&o.stderr)
        );
    }
    // A program is not a runtime.
    ok(&s.cc(&["build", "x.cig"]));
    let o = s.cc(&["build", "x.cig", "-o", "y", "--runtime", &exe_name("x")]);
    assert!(text(&o.stderr).contains("E1005"), "{}", text(&o.stderr));
    // Another machine's runtime is not found here unless given.
    let other = if cfg!(windows) {
        "x86_64-unknown-linux-musl"
    } else {
        "x86_64-pc-windows-msvc"
    };
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    s.env(&mut c);
    let o = c
        .env_remove("CIGCOMPILE_RUNTIME")
        .args(["build", "x.cig", "--target", other])
        .output()
        .unwrap();
    assert!(text(&o.stderr).contains("E1001"), "{}", text(&o.stderr));
    assert!(text(&o.stderr).contains("--runtime"), "{}", text(&o.stderr));
}

#[test]
fn a_pin_the_runtime_does_not_meet_is_refused() {
    let s = Sandbox::new();
    s.write("p.cig", "# cig 2.0\nexhale 1\n");
    let o = s.cc(&["build", "p.cig"]);
    assert_eq!(o.status.code(), Some(3));
    assert!(text(&o.stderr).contains("E1003"), "{}", text(&o.stderr));
    assert!(!s.exe("p").exists());
}

#[test]
fn a_folder_builds_every_script_into_bin_and_clean_takes_only_those_out() {
    let s = Sandbox::new();
    s.write("proj/a.cig", "exhale \"a\"\n");
    s.write("proj/b.cig", "exhale \"b\"\n");
    s.write("proj/bin/keep.txt", "not ours");
    let out = ok(&s.cc(&["build", "proj"]));
    // The path as the platform writes it: proj\a.cig on Windows.
    let sep = std::path::MAIN_SEPARATOR;
    assert!(
        out.contains(&format!("proj{sep}a.cig")) && out.contains(&format!("proj{sep}b.cig")),
        "{out}"
    );
    let a = format!("proj/bin/{}", exe_name("a"));
    assert_eq!(text(&s.prog(&a, &[]).stdout), "a\n");
    // The program says which script it came from: its name, not the path
    // it was built from (#9).
    let info = text(&s.prog(&a, &["--cig-program", "--json"]).stdout);
    assert!(info.contains("\"file\":\"a.cig\""), "{info}");
    // It says which compiler made it and which cig it embeds (#6, #15): the two versions a
    // trial of a newer cigcompile tells apart.
    let info: serde_json::Value = serde_json::from_str(info.trim()).expect("program info is JSON");
    assert_eq!(
        info["compiler"],
        format!("cigcompile {}", env!("CARGO_PKG_VERSION")),
        "{info}"
    );
    let cig = text(&s.cig(&["--version"]).stdout);
    assert_eq!(
        format!("cig {}", info["cig"].as_str().unwrap_or("?")),
        cig.trim(),
        "the program embeds the cig it was built on: {info}"
    );
    ok(&s.cc(&["clean", "proj"]));
    assert!(!s.path().join(&a).exists());
    assert!(
        s.path().join("proj/bin/keep.txt").exists(),
        "clean took something that was not a program"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn two_scripts_that_would_share_a_program_are_refused() {
    let s = Sandbox::new();
    s.write("proj/tool.cig", "exhale 1\n");
    s.write("proj/Tool.cig", "exhale 2\n");
    let o = s.cc(&["build", "proj"]);
    assert_eq!(o.status.code(), Some(3));
    assert!(text(&o.stderr).contains("E1007"), "{}", text(&o.stderr));
}

#[test]
fn test_compares_each_program_with_its_script() {
    let s = Sandbox::new();
    s.write(
        "w.cig",
        "pull f() {\n  stick unused = 1\n  snuff 2\n}\nburn {\n  fs.write_text(\"w.txt\", \"x\")\n}\nexhale f()\n",
    );
    let out = ok(&s.cc(&["test", "w.cig"]));
    assert!(out.contains("same     w.cig"), "{out}");
    assert!(!s.path().join("w.txt").exists(), "a dry run burned");
}

#[test]
fn check_needs_no_runtime_and_writes_nothing() {
    let s = Sandbox::new();
    s.write("c.cig", "exhale 1\n");
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    s.env(&mut c);
    let o = c
        .env_remove("CIGCOMPILE_RUNTIME")
        .args(["build", "--check", "c.cig"])
        .output()
        .unwrap();
    assert_eq!(text(&o.stdout), "checked c.cig\n", "{}", text(&o.stderr));
    assert!(!s.exe("c").exists());
}

#[test]
fn json_says_what_was_built() {
    let s = Sandbox::new();
    s.write("j.cig", "exhale 1\n");
    let out = ok(&s.cc(&["build", "--json", "j.cig"]));
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["name"], "j");
    assert_eq!(v["script"], "j.cig");
    assert_eq!(v["written"], true);
    assert_eq!(v["runtime"]["cig"], cigscript::VERSION);
    assert_eq!(v["sha256"].as_str().unwrap().len(), 64);
}

#[test]
fn a_program_changed_by_hand_is_built_again() {
    let s = Sandbox::new();
    s.write("h.cig", "exhale \"h\"\n");
    ok(&s.cc(&["build", "h.cig"]));
    let good = fs::read(s.exe("h")).unwrap();
    fs::write(s.exe("h"), b"not a program").unwrap();
    let again = ok(&s.cc(&["build", "h.cig"]));
    assert!(again.contains("compiled"), "{again}");
    assert_eq!(fs::read(s.exe("h")).unwrap(), good);
}

#[test]
fn a_build_that_changes_nothing_says_the_warnings_again() {
    let s = Sandbox::new();
    // An effect in a function, outside any burn: a warning, never an error.
    s.write(
        "w.cig",
        "pull f() {\n  fs.write_text(\"x.txt\", \"y\")\n}\nexhale \"ok\"\n",
    );
    let first = s.cc(&["build", "w.cig"]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    assert!(
        text(&first.stderr).contains("warning["),
        "{}",
        text(&first.stderr)
    );
    let again = s.cc(&["build", "w.cig"]);
    assert!(
        text(&again.stdout).contains("up to date"),
        "{}",
        text(&again.stdout)
    );
    assert_eq!(text(&again.stderr), text(&first.stderr));
}

/// A script nested deeper than the parser allows is refused (E208), as
/// `cig check` refuses it, never a stack overflow.
#[test]
fn a_deeply_nested_script_is_refused_not_a_crash() {
    let s = Sandbox::new();
    s.write(
        "deep.cig",
        &format!("exhale {}{}\n", "[".repeat(100_000), "]".repeat(100_000)),
    );
    let o = s.cc(&["build", "--check", "deep.cig"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o.stderr));
    assert!(text(&o.stderr).contains("E208"), "{}", text(&o.stderr));
}

/// #9: a program records its script's name, never the path it was built
/// from, so no folder of the build machine is in it, and one script gives
/// the same bytes however it was named.
#[test]
fn one_script_gives_the_same_bytes_however_it_is_named() {
    let sb = Sandbox::new();
    sb.write("tools/hello.cig", "exhale \"hello\"\n");
    let abs = sb.path().join("tools").join("hello.cig");
    let (by_path, by_name) = (exe_name("by-path"), exe_name("by-name"));
    ok(&sb.cc(&["build", abs.to_str().unwrap(), "-o", &by_path]));
    ok(&sb.cc(&["build", "tools/hello.cig", "-o", &by_name]));
    let a = fs::read(sb.path().join(&by_path)).unwrap();
    let b = fs::read(sb.path().join(&by_name)).unwrap();
    assert!(a == b, "the same script built to different bytes");
    let folder = sb.path().to_string_lossy().to_string();
    assert!(
        !a.windows(folder.len()).any(|w| w == folder.as_bytes()),
        "the build machine's folder is in the program"
    );
    assert_eq!(ok(&sb.prog(&by_path, &[])).trim(), "hello");
}

/// A script named by a path says `tools/x.cig:1:8` when it fails, its
/// program `x.cig:1:8` (#9): `cigcompile test` hears the two as the same.
#[test]
fn test_hears_a_script_named_by_a_path_as_its_program() {
    let s = Sandbox::new();
    s.write("tools/x.cig", "exhale args[5]\n");
    let o = s.cc(&["test", "tools/x.cig"]);
    assert!(
        o.status.success() && text(&o.stdout).contains("same"),
        "exit {:?}\n{}{}",
        o.status.code(),
        text(&o.stdout),
        text(&o.stderr)
    );
}

/// The same kind of machine with the other CPU, and another kind of machine.
fn other_machines() -> Vec<&'static str> {
    use std::env::consts::{ARCH, OS};
    let other_cpu = match (OS, ARCH) {
        ("linux", "x86_64") => Some("aarch64-unknown-linux-musl"),
        ("linux", "aarch64") => Some("x86_64-unknown-linux-musl"),
        ("macos", "aarch64") => Some("x86_64-apple-darwin"),
        ("macos", "x86_64") => Some("aarch64-apple-darwin"),
        ("windows", "x86_64") => Some("aarch64-pc-windows-msvc"),
        ("windows", "aarch64") => Some("x86_64-pc-windows-msvc"),
        _ => None,
    };
    let other_kind = if cfg!(windows) {
        "x86_64-unknown-linux-musl"
    } else {
        "x86_64-pc-windows-msvc"
    };
    other_cpu.into_iter().chain([other_kind]).collect()
}

/// A runtime is checked as the runtime for the machine asked for, its kind
/// of executable and its CPU, even after the build index has come to know
/// it as this machine's: that once let a Linux cig through as a Windows
/// runtime, and wrote an ELF program named for Windows.
#[test]
fn a_runtime_known_here_is_still_refused_for_another_machine() {
    let s = Sandbox::new();
    s.write("x.cig", "exhale 1\n");
    ok(&s.cc(&["build", "x.cig"]));
    for t in other_machines() {
        let o = s.cc(&["build", "x.cig", "--target", t, "-o", "y"]);
        assert_eq!(o.status.code(), Some(3), "{t}: {}", text(&o.stderr));
        assert!(
            text(&o.stderr).contains("E1002"),
            "{t}: {}",
            text(&o.stderr)
        );
        assert!(!s.path().join("y").exists(), "{t}: a program was written");
    }
}

/// What clean takes out is what a build of this path wrote there (#28). A
/// program of the same name, built in another folder and copied here, is
/// kept and named, unless --force.
#[test]
fn clean_keeps_a_program_built_elsewhere_unless_forced() {
    let s = Sandbox::new();
    s.write("other/tidy.cig", "exhale \"a different tidy\"\n");
    s.write("cl/tidy.cig", "exhale \"this tidy\"\n");
    let run = |dir: &str, args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
        s.env(&mut c);
        c.current_dir(s.path().join(dir))
            .args(args)
            .output()
            .unwrap()
    };
    ok(&run("other", &["build", "tidy.cig"]));
    let from = s.path().join("other").join(exe_name("tidy"));
    let here = s.path().join("cl").join(exe_name("tidy"));
    fs::copy(&from, &here).unwrap();
    let out = ok(&run("cl", &["clean", "tidy.cig"]));
    assert!(out.contains("kept") && out.contains("--force"), "{out}");
    assert!(here.exists(), "clean took a program it did not write");
    let out = ok(&run("cl", &["clean", "--force", "tidy.cig"]));
    assert!(out.contains("removed"), "{out}");
    assert!(!here.exists());
    // What this build wrote goes, and the copy it was made from stays.
    ok(&run("cl", &["build", "tidy.cig"]));
    let out = ok(&run("cl", &["clean", "tidy.cig"]));
    assert!(out.contains("removed"), "{out}");
    assert!(!here.exists());
    assert!(from.exists());
}

/// With the build index gone, clean cannot tell what it wrote: it keeps the
/// program and says --force (#28).
#[test]
fn clean_with_no_build_index_keeps_and_says_force() {
    let s = Sandbox::new();
    s.write("t.cig", "exhale 1\n");
    ok(&s.cc(&["build", "t.cig"]));
    fs::remove_file(s.path().join("home/cache/compile/index.json")).unwrap();
    let out = ok(&s.cc(&["clean", "t.cig"]));
    assert!(out.contains("kept") && out.contains("--force"), "{out}");
    assert!(s.exe("t").exists());
    let v = text(&s.cc(&["clean", "--json", "t.cig"]).stdout);
    assert!(v.contains("\"kept\""), "{v}");
}

/// A benchmark whose output is not its `.expect` file is WRONG and gets no
/// time: a fast wrong answer is a bug, not a result (#30).
#[test]
fn a_wrong_output_fails_before_timing() {
    let s = Sandbox::new();
    s.write("set/x.cig", "exhale 0\n");
    s.write("set/x.expect", "1\n");
    let o = s.cc(&["bench", "--set", "set", "--runs", "2"]);
    let (out, err) = (text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(1), "{out}{err}");
    let row = out
        .lines()
        .find(|l| l.starts_with("x "))
        .unwrap_or_default();
    assert!(row.contains("WRONG"), "{out}");
    assert!(err.contains("x (interpreted) is WRONG"), "{err}");
}

/// The report for a pull request comment is a Markdown table (#30).
#[test]
fn the_markdown_report_renders() {
    let s = Sandbox::new();
    s.write("set/one.cig", "exhale 1\n");
    s.write("set/one.expect", "1\n");
    let out = ok(&s.cc(&["bench", "--set", "set", "--runs", "2", "--markdown"]));
    assert!(out.contains("| benchmark | stresses |"), "{out}");
    assert!(out.contains("| `one` |"), "{out}");
    assert!(out.contains("| budget (#14) |"), "{out}");
    let v: serde_json::Value =
        serde_json::from_str(ok(&s.cc(&["bench", "--set", "set", "--runs", "2", "--json"])).trim())
            .unwrap();
    assert_eq!(v["programs"][0]["name"], "one");
    assert!(
        v["programs"][0]["interpreted"]["median_ms"].is_number(),
        "{v}"
    );
}

/// The machine a glibc build of these tests is on, as the build says it.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn gnu_triple() -> String {
    format!("{}-unknown-linux-gnu", std::env::consts::ARCH)
}

/// A runtime given by hand that links glibc still builds, and the build
/// says what its programs need (#27). A glibc build's cig-runtime is one.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn a_dynamic_runtime_given_by_hand_warns_and_says_gnu() {
    let s = Sandbox::new();
    s.write("x.cig", "exhale 1\n");
    let o = s.cc(&["build", "x.cig"]);
    let (out, err) = (text(&o.stdout), text(&o.stderr));
    assert!(o.status.success(), "{err}");
    assert!(
        out.contains(&format!("for {} (glibc ", gnu_triple())),
        "{out}"
    );
    assert!(
        err.contains("warning: ") && err.contains("dynamically linked"),
        "{err}"
    );
    let o = s.cc(&["build", "--json", "x.cig"]);
    let v: serde_json::Value = serde_json::from_str(text(&o.stdout).trim()).unwrap();
    assert_eq!(v["target"], gnu_triple());
    assert!(v["needs"].as_str().unwrap().starts_with("glibc "), "{v}");
    assert!(text(&o.stderr).is_empty(), "json says it in the record");
}

/// A dynamically linked cig found here is passed over for a static Linux
/// target; with nothing else here and no fetching, the build is refused
/// with E1008 and writes nothing (#27).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn a_dynamic_runtime_found_here_is_passed_over_and_offline_refuses() {
    let s = Sandbox::new();
    s.write("x.cig", "exhale 1\n");
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    s.env(&mut c);
    let o = c
        .env_remove("CIGCOMPILE_RUNTIME")
        .env("PATH", s.path())
        .args(["build", "x.cig"])
        .output()
        .unwrap();
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(3), "{err}");
    assert!(
        err.contains("E1008") && err.contains("needs glibc"),
        "{err}"
    );
    assert!(err.contains("cigcompile fetch"), "{err}");
    assert!(!s.exe("x").exists(), "a program was written");
}

/// A script whose name holds an invisible character is refused before
/// anything is written (E1009): cig would refuse to run the program
/// (otmof-ops/cig-script#137), and the name shows as another.
#[cfg(unix)]
#[test]
fn a_script_whose_name_is_not_printable_is_refused() {
    let s = Sandbox::new();
    let name = "tidy\u{202e}gpj.cig";
    s.write(name, "exhale 1\n");
    let o = s.cc(&["build", name, "-o", "tidy"]);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(3), "{err}");
    assert!(err.contains("E1009"), "{err}");
    assert!(
        err.contains("\\u{202e}"),
        "the name is shown escaped: {err}"
    );
    assert!(!s.path().join("tidy").exists(), "a program was written");
}

/// #33, #39: `reduce` cuts a script down to what its test needs, and every
/// line it keeps still passes `cig check`. The test here is a CigScript
/// script (it runs on every machine): interesting while the candidate
/// still says "boom".
#[test]
fn reduction_keeps_the_interest_and_is_small() {
    let s = Sandbox::new();
    let noise: String = (0..12)
        .map(|n| format!("roll v{n} = {n}\nexhale \"line {n}\"\n"))
        .collect();
    s.write(
        "big.cig",
        &format!(
            "{noise}pull twice(x) {{\n  snuff x * 2\n}}\nif v3 < v7 {{\n  exhale \"boom\", twice(v3)\n}}\nexhale twice(v11)\n"
        ),
    );
    s.write(
        "boom.cig",
        "if fs.read_text(args[0]).contains(\"boom\") {\n  exit(0)\n}\nexit(1)\n",
    );
    let before = fs::read_to_string(s.path().join("big.cig")).unwrap();
    let out = ok(&s.cc(&["reduce", "big.cig", "--", RT, "run", "boom.cig", "--", "{}"]));
    assert!(out.contains("reduced big.cig from 31 lines to"), "{out}");
    let reduced = fs::read_to_string(s.path().join("big.reduced.cig")).unwrap();
    assert!(reduced.contains("boom"), "{reduced}");
    assert!(
        reduced.lines().count() <= 8,
        "not reduced far enough:\n{reduced}"
    );
    // What reduce promises: the result still passes cig check, and the
    // test still holds on it (here, that it says "boom" somewhere).
    ok(&s.cig(&["check", "big.reduced.cig"]));
    // The original is untouched; a script that is not interesting to begin
    // with is refused; one that does not check is said as cig check says.
    assert_eq!(
        fs::read_to_string(s.path().join("big.cig")).unwrap(),
        before
    );
    s.write("calm.cig", "exhale \"calm\"\n");
    let no = s.cc(&[
        "reduce", "calm.cig", "--", RT, "run", "boom.cig", "--", "{}",
    ]);
    assert_eq!(no.status.code(), Some(3), "{}", text(&no.stderr));
    assert!(
        text(&no.stderr).contains("not interesting to begin with"),
        "{}",
        text(&no.stderr)
    );
    s.write("broken.cig", "exhale (\n");
    let bad = s.cc(&[
        "reduce",
        "broken.cig",
        "--",
        RT,
        "run",
        "boom.cig",
        "--",
        "{}",
    ]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad.stderr));
    // At stage A a program never differs from its script, so the default
    // test finds nothing to reduce, and says so.
    let same = s.cc(&["reduce", "calm.cig"]);
    assert_eq!(same.status.code(), Some(3), "{}", text(&same.stderr));
    assert!(
        text(&same.stderr).contains("finds no difference"),
        "{}",
        text(&same.stderr)
    );
}

/// #33: `-O0` is lowering only, `-O1` (the default) folds and prunes,
/// `--passes` runs exactly the passes named, in order, and
/// `--passes-diff` says what each one changed, and which changed nothing.
#[test]
fn levels_and_pass_lists_shape_the_emitted_ir() {
    let s = Sandbox::new();
    s.write("f.cig", "stick a = 2 + 3\nstick b = 7\nexhale a, b\n");
    let o0 = ok(&s.cc(&["build", "f.cig", "--emit", "cir", "-O0"]));
    assert!(o0.contains("bin +") && !o0.contains("const 5"), "{o0}");
    let o1 = ok(&s.cc(&["build", "f.cig", "--emit", "cir"]));
    assert!(!o1.contains("bin +") && o1.contains("const 5"), "{o1}");
    assert!(
        !o1.contains("const 2 "),
        "dead-pure kept the folded operands: {o1}"
    );
    assert_eq!(ok(&s.cc(&["build", "f.cig", "--emit", "cir", "-O2"])), o1);
    let fold_only = ok(&s.cc(&["build", "f.cig", "--emit", "cir", "--passes", "fold-consts"]));
    assert!(
        fold_only.contains("const 5") && fold_only.contains("const 2 "),
        "{fold_only}"
    );
    let diffed = ok(&s.cc(&[
        "build",
        "f.cig",
        "--emit",
        "cir",
        "--passes",
        "dead-pure,fold-consts,dead-pure",
        "--passes-diff",
    ]));
    assert!(
        diffed.contains("=== dead-pure: no change in f.cig"),
        "the first dead-pure has nothing to prune: {diffed}"
    );
    assert!(
        diffed.contains("--- f.cig before fold-consts")
            && diffed.contains("-  %2 = bin + %0, %1")
            && diffed.contains("+  %2 = const 5"),
        "{diffed}"
    );
    assert!(
        diffed.contains("--- f.cig before dead-pure"),
        "the second dead-pure prunes the folded operands: {diffed}"
    );
    let bad = s.cc(&["build", "f.cig", "--emit", "cir", "--passes", "inline"]);
    assert_eq!(bad.status.code(), Some(3));
    assert!(
        text(&bad.stderr).contains("there is no pass `inline`")
            && text(&bad.stderr).contains("fold-consts")
            && text(&bad.stderr).contains("copy-prop")
            && text(&bad.stderr).contains("sccp")
            && text(&bad.stderr).contains("dead-pure"),
        "{}",
        text(&bad.stderr)
    );
    let both = s.cc(&[
        "build",
        "f.cig",
        "--emit",
        "cir",
        "-O1",
        "--passes",
        "dead-pure",
    ]);
    assert_eq!(both.status.code(), Some(3), "-O and --passes together");
    let no_emit = s.cc(&["build", "f.cig", "--passes-diff"]);
    assert_eq!(
        no_emit.status.code(),
        Some(3),
        "--passes-diff without --emit"
    );
}

/// Where a format 2 program's parts lie in its file (CigScript's
/// docs/PROGRAMS.md): the payload's start, the record, each section's body,
/// the table and the trailer.
struct Layout {
    p: usize,
    record: std::ops::Range<usize>,
    sections: Vec<(String, std::ops::Range<usize>)>,
    table: std::ops::Range<usize>,
    trailer: usize,
}

fn le(b: &[u8]) -> usize {
    b.iter().rev().fold(0usize, |n, x| (n << 8) | *x as usize)
}

fn layout(bytes: &[u8]) -> Layout {
    let trailer = bytes.len() - 56;
    assert_eq!(
        &bytes[trailer..trailer + 8],
        b"CIGPROG2",
        "a format 2 program"
    );
    let len = le(&bytes[trailer + 8..trailer + 16]);
    let record_len = le(&bytes[trailer + 16..trailer + 20]);
    let count = le(&bytes[trailer + 20..trailer + 22]);
    let p = trailer - len;
    let table = trailer - 64 * count..trailer;
    let sections = bytes[table.clone()]
        .as_chunks::<64>()
        .0
        .iter()
        .map(|e| {
            let id = String::from_utf8_lossy(&e[..8])
                .trim_end_matches('\0')
                .to_string();
            let at = p + le(&e[16..24]);
            (id, at..at + le(&e[24..32]))
        })
        .collect();
    Layout {
        p,
        record: p..p + record_len,
        sections,
        table,
        trailer,
    }
}

/// The record of the program at `path`, as cig reads it.
fn record_of(path: &Path) -> cigscript::program::Record {
    let mut f = fs::File::open(path).unwrap();
    cigscript::program::read(&mut f)
        .expect("the program reads")
        .expect("a program")
        .record()
        .expect("format 2")
        .clone()
}

/// The parts `verify` says differ.
fn differing(out: &Output) -> Vec<String> {
    let json: serde_json::Value = serde_json::from_str(text(&out.stdout).trim())
        .unwrap_or_else(|_| panic!("verify --json: {}", text(&out.stdout)));
    json["parts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["verdict"] == "differs")
        .map(|p| p["part"].as_str().unwrap().to_string())
        .collect()
}

/// #40: `verify` reads a program part by part and names the one that
/// differs: for format 2 the runtime, the record, each section, the table,
/// the padding and the trailer; for format 1 the runtime, the payload, the
/// script and the whole file.
#[test]
fn verify_names_the_part_that_differs() {
    let s = Sandbox::new();
    s.write("hi.cig", "exhale \"hi\"\n");
    ok(&s.cc(&["build", "hi.cig", "--stage", "b"]));
    let prog = exe_name("hi");
    let good = ok(&s.cc(&["verify", &prog, "--runtime", RT, "--script", "hi.cig"]));
    for part in [
        "runtime",
        "record",
        "section source",
        "section bytecode",
        "section table",
        "padding",
        "trailer",
    ] {
        assert!(
            good.lines()
                .any(|l| l.trim_start().starts_with(part) && l.contains(" ok ")),
            "{part}: {good}"
        );
    }
    assert!(good.contains("what hi.cig lowers to at -O1"), "{good}");
    let json: serde_json::Value =
        serde_json::from_str(ok(&s.cc(&["--json", "verify", &prog, "--runtime", RT])).trim())
            .unwrap();
    assert_eq!(json["ok"], true, "{json}");
    // The runtime this test built is not one of cig's release assets.
    let plain = s.cc(&["verify", &prog]);
    assert_eq!(plain.status.code(), Some(1), "{}", text(&plain.stdout));
    assert!(
        text(&plain.stdout).contains("none of cig"),
        "{}",
        text(&plain.stdout)
    );
    // The script changed since the build: its section is named.
    s.write("hi.cig", "exhale \"bye\"\n");
    let r = s.cc(&[
        "--json",
        "verify",
        &prog,
        "--runtime",
        RT,
        "--script",
        "hi.cig",
    ]);
    assert_eq!(r.status.code(), Some(1));
    assert_eq!(
        differing(&r),
        ["section source", "section bytecode"],
        "{}",
        text(&r.stdout)
    );
    assert!(
        text(&r.stdout).contains("changed since the build, from line 1"),
        "{}",
        text(&r.stdout)
    );
    // A format 1 program keeps its parts.
    let runtime = fs::read(RT).unwrap();
    let one = cigscript::program::append(
        &runtime,
        &cigscript::program::Program::new(
            "one",
            "one.cig",
            "exhale 1\n",
            &format!("cigcompile {}", env!("CARGO_PKG_VERSION")),
        ),
    );
    fs::write(s.path().join("one"), &one).unwrap();
    s.write("one.cig", "exhale 1\n");
    let good = ok(&s.cc(&["verify", "one", "--runtime", RT, "--script", "one.cig"]));
    for part in ["runtime", "payload", "script", "whole"] {
        assert!(
            good.lines()
                .any(|l| l.trim_start().starts_with(part) && l.contains(" ok ")),
            "{part}: {good}"
        );
    }
    let flip = |name: &str, at: usize| {
        let mut b = one.clone();
        b[at] ^= 0xff;
        fs::write(s.path().join(name), b).unwrap();
    };
    flip("in-payload", one.len() - 60);
    flip("in-trailer", one.len() - 5);
    for damaged in ["in-payload", "in-trailer"] {
        let r = s.cc(&["verify", damaged, "--runtime", RT]);
        assert_eq!(r.status.code(), Some(1), "{damaged}");
        assert!(
            text(&r.stdout).contains("damaged"),
            "{damaged}: {}",
            text(&r.stdout)
        );
    }
    // Something that is not a program at all.
    s.write("plain.txt", "not a program\n");
    assert_eq!(s.cc(&["verify", "plain.txt"]).status.code(), Some(3));
}

/// Payload format 2 (cig-compile 0004, step 5): one byte changed in each
/// part of a stage b program is named by that part, and only that part:
/// the runtime, the record, the section table, each section, the padding
/// and the trailer.
#[test]
fn verify_detects_a_changed_byte() {
    let s = Sandbox::new();
    // A name long enough that the record is not a multiple of 16: there
    // is padding before the first body.
    let mut script = None;
    for n in 0..16 {
        let name = format!("p{}", "q".repeat(n));
        s.write(
            &format!("{name}.cig"),
            "stick n = 2\nexhale \"n is ${n * 21}\"\n",
        );
        ok(&s.cc(&["build", &format!("{name}.cig"), "--stage", "b"]));
        let bytes = fs::read(s.exe(&name)).unwrap();
        let l = layout(&bytes);
        if l.sections[0].1.start > l.record.end {
            script = Some((name, bytes, l));
            break;
        }
    }
    let (name, bytes, l) = script.expect("a record with padding after it");
    assert_eq!(
        l.sections
            .iter()
            .map(|(i, _)| i.as_str())
            .collect::<Vec<_>>(),
        ["source", "bytecode"]
    );
    let good = s.cc(&["--json", "verify", &exe_name(&name), "--runtime", RT]);
    assert_eq!(
        differing(&good),
        Vec::<String>::new(),
        "{}",
        text(&good.stdout)
    );
    let name_at = l.record.start
        + bytes[l.record.clone()]
            .windows(8)
            .position(|w| w == b"\"name\":\"")
            .unwrap()
        + 8;
    let mut cases: Vec<(String, usize, u8)> = vec![
        ("runtime".into(), l.p / 2, 0xff),
        // `p` to `q`: still a name, so only the head sha256 tells.
        ("record".into(), name_at, 0x01),
        // A byte of the first entry's sha256.
        ("section table".into(), l.table.start + 40, 0xff),
        ("padding".into(), l.record.end, 0x01),
        // The trailer's flags.
        ("trailer".into(), l.trailer + 22, 0x01),
        // Its payload length.
        ("trailer".into(), l.trailer + 9, 0x01),
    ];
    for (id, body) in &l.sections {
        cases.push((format!("section {id}"), body.start + body.len() / 2, 0xff));
    }
    for (n, (part, at, mask)) in cases.iter().enumerate() {
        let mut b = bytes.clone();
        b[*at] ^= mask;
        let file = format!("changed-{n}");
        fs::write(s.path().join(&file), b).unwrap();
        let r = s.cc(&["--json", "verify", &file, "--runtime", RT]);
        assert_eq!(r.status.code(), Some(1), "{part}: {}", text(&r.stdout));
        assert_eq!(
            differing(&r),
            std::slice::from_ref(part),
            "byte {at} ({part}): {}",
            text(&r.stdout)
        );
    }
}

/// Without `--stage` a build makes the best stage that can be had: stage
/// c for a script with something to compile, where this machine loads
/// native code (this build's runtime runs it); stage b for a script that
/// lowers, there and everywhere else; and neither says a note. A script
/// that does not lower is stage a, with a note naming the construct.
/// `--stage b` refuses such a script with E1010 at the construct;
/// `--stage a` always makes stage a.
#[test]
fn no_flag_makes_the_best_stage_and_stage_a_and_b_are_asked_for() {
    let s = Sandbox::new();
    s.write("lowers.cig", "exhale \"hi\"\n");
    s.write(
        "loops.cig",
        "roll t = 0\nfor i in 0..1000 {\n  t += i\n}\nexhale t\n",
    );
    s.write(
        "packs.cig",
        "pack { root() }\npull root() {\n  snuff \".\"\n}\nexhale \"packed\"\n",
    );
    let sections = |script: &str| {
        let mut f = fs::File::open(s.exe(script)).unwrap();
        let l = cigscript::program::read(&mut f).unwrap().unwrap();
        let r = l.record().unwrap();
        (r.stage, r.opt.clone(), l.entry("bytecode").is_some())
    };
    // Nothing to compile: stage b, and nothing is said.
    let built = s.cc(&["build", "lowers.cig"]);
    let (out, err) = (ok(&built), text(&built.stderr));
    assert!(out.contains("stage b)") && !out.contains("native"), "{out}");
    assert!(!err.contains("note:"), "{err}");
    assert_eq!(
        sections("lowers"),
        (cigscript::program::Stage::B, "1".to_string(), true)
    );
    // A loop of arithmetic: stage c where this machine loads native
    // code, stage b where it does not, and nothing is said either way.
    let built = s.cc(&["build", "loops.cig"]);
    let (out, err) = (ok(&built), text(&built.stderr));
    assert!(!err.contains("note:"), "{err}");
    if NATIVE {
        assert!(
            out.contains("stage c)") && out.contains("\n  native the top level compiled\n"),
            "{out}"
        );
        assert_eq!(sections("loops").0, cigscript::program::Stage::C);
    } else {
        assert!(out.contains("stage b)") && !out.contains("native"), "{out}");
        assert_eq!(sections("loops").0, cigscript::program::Stage::B);
    }
    assert_eq!(text(&s.prog(&exe_name("loops"), &[]).stdout), "499500\n");
    // A script that does not lower: stage a, and the note names why.
    let built = s.cc(&["build", "packs.cig"]);
    let (out, err) = (ok(&built), text(&built.stderr));
    assert!(out.contains("stage a)"), "{out}");
    assert!(
        err.contains("note: packs.cig is a stage a program: packs.cig:1:1: a `pack` root that runs a pull or a function is not lowered to bytecode\n"),
        "{err}"
    );
    assert_eq!(
        sections("packs"),
        (cigscript::program::Stage::A, "1".to_string(), false)
    );
    assert_eq!(text(&s.prog(&exe_name("packs"), &[]).stdout), "packed\n");
    // --stage b: built, and recorded.
    let out = ok(&s.cc(&["build", "lowers.cig", "--stage", "b", "-o", &exe_name("b1")]));
    assert!(out.contains("stage b)"), "{out}");
    assert_eq!(record_of(&s.exe("b1")).stage, cigscript::program::Stage::B);
    // --stage b on a script that does not lower: refused at the
    // construct, nothing written.
    let refused = s.cc(&["build", "packs.cig", "--stage", "b", "-o", "nope"]);
    assert_eq!(refused.status.code(), Some(3));
    let err = text(&refused.stderr);
    assert!(err.contains("E1010"), "{err}");
    assert!(err.contains("packs.cig:1:1"), "{err}");
    assert!(
        err.contains("a `pack` root that runs a pull or a function"),
        "{err}"
    );
    assert!(!s.path().join("nope").exists());
    // --stage a: stage a, whatever the script, with no bytecode.
    ok(&s.cc(&["build", "lowers.cig", "--stage", "a", "-o", &exe_name("la")]));
    assert_eq!(
        sections("la"),
        (cigscript::program::Stage::A, "1".to_string(), false)
    );
    // --stage b at -O0: the level is recorded.
    ok(&s.cc(&[
        "build",
        "lowers.cig",
        "--stage",
        "b",
        "-O",
        "0",
        "-o",
        &exe_name("lb"),
    ]));
    let r = record_of(&s.exe("lb"));
    assert_eq!(
        (r.stage, r.opt.as_str()),
        (cigscript::program::Stage::B, "0")
    );
    assert_eq!(text(&s.prog(&exe_name("lb"), &[]).stdout), "hi\n");
    assert_eq!(text(&s.prog(&exe_name("la"), &[]).stdout), "hi\n");
}

/// `--args direct` (cig-compile#8): the program takes every argument as
/// its script's, flags included, and takes no run flags; a script's
/// `pack { own_flags: true }` says the same, and without either a leading
/// flag is the run's.
#[test]
fn args_direct() {
    let s = Sandbox::new();
    s.write("echo.cig", "exhale args\n");
    s.write("own.cig", "pack { \".\", own_flags: true }\nexhale args\n");
    ok(&s.cc(&[
        "build",
        "echo.cig",
        "--args",
        "direct",
        "-o",
        &exe_name("direct"),
    ]));
    ok(&s.cc(&["build", "echo.cig", "-o", &exe_name("plain")]));
    ok(&s.cc(&["build", "own.cig"]));
    assert!(record_of(&s.exe("direct")).own_flags);
    assert!(!record_of(&s.exe("plain")).own_flags);
    assert!(record_of(&s.exe("own")).own_flags);
    for p in ["direct", "own"] {
        let o = s.prog(&exe_name(p), &["--dry-run", "--help", "x"]);
        assert_eq!(
            text(&o.stdout),
            "[\"--dry-run\", \"--help\", \"x\"]\n",
            "{p}: {}",
            text(&o.stderr)
        );
    }
    let o = s.prog(&exe_name("plain"), &["--version"]);
    assert_eq!(o.status.code(), Some(3), "{}", text(&o.stderr));
    assert!(text(&o.stderr).contains("E1052"), "{}", text(&o.stderr));
    // The flag is part of what a program is: the same script is two programs.
    assert_ne!(
        fs::read(s.exe("direct")).unwrap(),
        fs::read(s.exe("plain")).unwrap()
    );
    let unknown = s.cc(&["build", "echo.cig", "--args", "all"]);
    assert_eq!(unknown.status.code(), Some(3), "{}", text(&unknown.stderr));
}

/// A stage b program whose bytecode section is damaged refuses to run
/// (E1050) and never runs its source instead; it still answers
/// `--cig-program`, which reads no body.
#[test]
fn a_stage_b_program_refuses_a_damaged_bytecode_section_and_still_answers_cig_program() {
    let s = Sandbox::new();
    s.write(
        "b.cig",
        "burn {\n  fs.write_text(\"ran.txt\", \"ran\")\n}\nexhale \"ran\"\n",
    );
    ok(&s.cc(&["build", "b.cig", "--stage", "b"]));
    let mut bytes = fs::read(s.exe("b")).unwrap();
    let l = layout(&bytes);
    let (_, code) = l.sections.iter().find(|(i, _)| i == "bytecode").unwrap();
    bytes[code.start + code.len() / 2] ^= 0xff;
    fs::write(s.exe("damaged"), &bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(s.exe("damaged"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let run = s.prog(&exe_name("damaged"), &[]);
    assert_eq!(run.status.code(), Some(3), "{}", text(&run.stderr));
    assert!(text(&run.stderr).contains("E1050"), "{}", text(&run.stderr));
    assert_eq!(text(&run.stdout), "");
    assert!(
        !s.path().join("ran.txt").exists(),
        "the source never runs instead"
    );
    let info = s.prog(&exe_name("damaged"), &["--cig-program", "--json"]);
    assert_eq!(info.status.code(), Some(0), "{}", text(&info.stderr));
    let j: serde_json::Value = serde_json::from_str(text(&info.stdout).trim()).unwrap();
    assert!(text(&info.stdout).contains("bytecode"), "{j}");
    // The undamaged program runs.
    assert_eq!(text(&s.prog(&exe_name("b"), &[]).stdout), "ran\n");
}

/// Where a stage c program can be had: Linux and macOS on x86-64 and
/// aarch64, and Windows on x86-64 (`native_arch` in `src/build.rs`; the
/// runtime these tests build with is this build's, which runs stage c).
const NATIVE: bool = cfg!(any(
    all(
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_arch = "x86_64", windows)
));

/// A copy of this build's runtime that says it runs stages a and b, as
/// cig's 1.25.0 release does by saying nothing: a cig from before stage c.
fn a_runtime_without_stage_c(s: &Sandbox) -> PathBuf {
    let mut runtime = fs::read(RT).unwrap();
    let mark = b"\0cig-runtime-stages=abc\0";
    let at = runtime
        .windows(mark.len())
        .position(|w| w == mark)
        .expect("this build's runtime says the stages it runs");
    // `ab`: the mark ends one letter sooner.
    runtime[at + mark.len() - 2] = 0;
    let old = s.exe("old-cig");
    fs::write(&old, &runtime).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&old, fs::Permissions::from_mode(0o755)).unwrap();
    }
    old
}

/// `--stage c` on a machine that loads no native code: refused (E1011)
/// for the machine, with the way that works there, and nothing built.
fn refused_here(o: &Output) {
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(3), "{err}");
    assert_eq!(text(&o.stdout), "", "{err}");
    assert!(
        err.contains("E1011")
            && err.contains(
                " cannot be a stage c program: native code is built for Linux and macOS on x86-64 and aarch64 and for Windows on x86-64, not for "
            ),
        "{err}"
    );
    assert!(err.contains("leave out --stage c: a build for "), "{err}");
}

/// The stages of this compiler's programs that cig's pinned release runs:
/// `STAGES` in `src/digests.rs`, and stage a alone where `BYTECODE` there
/// is not the version this compiler writes.
fn pinned_stages() -> String {
    if pinned_bytecode() != BYTECODE {
        return "a".to_string();
    }
    pinned("STAGES: &str")
}

/// The bytecode this compiler writes.
const BYTECODE: u32 = cigscript::cig_bytecode::FORMAT_VERSION as u32;

/// The bytecode cig's pinned release reads.
fn pinned_bytecode() -> u32 {
    pinned("BYTECODE: u32").parse().expect("a number")
}

/// The value of a constant of `src/digests.rs`.
fn pinned(name: &str) -> String {
    let digests = repo_text("src/digests.rs");
    let start = format!("pub const {name} = ");
    digests
        .lines()
        .find_map(|l| l.strip_prefix(&start))
        .and_then(|rest| rest.strip_suffix(';'))
        .unwrap_or_else(|| panic!("src/digests.rs has no {name}"))
        .trim_matches('"')
        .to_string()
}

/// A copy of this build's runtime that says it reads the bytecode before
/// this one: a cig of the pinned version from another source.
fn a_runtime_that_reads_another_bytecode(s: &Sandbox) -> PathBuf {
    let mut runtime = fs::read(RT).unwrap();
    let mark = format!("\0cig-runtime-bytecode={BYTECODE}\0");
    let at = runtime
        .windows(mark.len())
        .position(|w| w == mark.as_bytes())
        .expect("this build's runtime says the bytecode it reads");
    runtime[at + mark.len() - 2] -= 1;
    let other = s.exe("other-cig");
    fs::write(&other, &runtime).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&other, fs::Permissions::from_mode(0o755)).unwrap();
    }
    other
}

/// A script with a function that compiles to native code (`fib`) and
/// one that does not (`label` makes a string).
const TYPED: &str = "pull fib(n) {\n  if n < 2 { snuff n }\n  snuff fib(n - 1) + fib(n - 2)\n}\npull label(n) { snuff \"fib = ${n}\" }\nexhale label(fib(20))\n";

/// A program ends its process at once, with whatever it holds. What it printed is out by
/// then, down to a last line behind more than any buffer has, and where it can't get out
/// the program says so.
#[test]
fn a_programs_last_line_is_out_before_its_process_ends() {
    let s = Sandbox::new();
    let script = "for i in 0..3000 { exhale \"line ${i} of what is longer than a buffer\" }\n\
                  exhale \"the last one\"\n";
    s.write("many.cig", script);
    ok(&s.cc(&["build", "many.cig"]));
    let out = ok(&s.prog(&exe_name("many"), &[]));
    assert_eq!(out.lines().count(), 3001);
    assert_eq!(out.lines().last(), Some("the last one"));
    #[cfg(target_os = "linux")]
    {
        let full = fs::OpenOptions::new().write(true).open("/dev/full");
        let mut c = Command::new(s.exe("many"));
        s.env(&mut c);
        let out = c.stdout(full.expect("it opens")).output().unwrap();
        let said = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{said}");
        assert!(said.contains("could not write output"), "{said}");
    }
}

/// `--stage c`: where native code can be had the program is a stage c
/// program, with native code for the functions that compile and a line
/// that counts them, and it runs the same with its native code and
/// without. Where this machine loads none it is refused (E1011), and
/// the build with no flag makes the stage b program, which runs the same.
#[test]
fn stage_c_compiles_what_it_can_and_the_program_runs_the_same() {
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    let built = s.cc(&["build", "typed.cig", "--stage", "c"]);
    if !NATIVE {
        refused_here(&built);
        assert!(!s.exe("typed").exists());
        let built = s.cc(&["build", "typed.cig"]);
        let (out, err) = (ok(&built), text(&built.stderr));
        assert!(out.contains("stage b)") && !out.contains("native"), "{out}");
        assert!(!err.contains("note:"), "{err}");
        assert_eq!(
            record_of(&s.exe("typed")).stage,
            cigscript::program::Stage::B
        );
        assert_eq!(
            text(&s.prog(&exe_name("typed"), &[]).stdout),
            "fib = 6765\n"
        );
        return;
    }
    let (out, err) = (ok(&built), text(&built.stderr));
    let r = record_of(&s.exe("typed"));
    assert!(out.contains("stage c)"), "{out}");
    assert!(
        out.contains("\n  native 1 function compiled, 1 left to the bytecode\n"),
        "{out}"
    );
    assert!(!err.contains("note:"), "{err}");
    assert_eq!(r.stage, cigscript::program::Stage::C);
    let bytes = fs::read(s.exe("typed")).unwrap();
    let l = layout(&bytes);
    let ids: Vec<&str> = l.sections.iter().map(|(i, _)| i.as_str()).collect();
    assert_eq!(ids, ["source", "bytecode", "native", "pieces"]);
    // The section a program maps lies on a 64 KiB boundary of the file.
    let (_, native) = &l.sections[2];
    assert_eq!(native.start % 65_536, 0);
    let t = cig_native::Tables::parse(&bytes[native.clone()]).expect("its tables");
    assert_eq!(t.entries.len(), 1);
    assert_eq!(
        (t.entries[0].args.as_slice(), t.entries[0].ret),
        ([cig_native::Ty::Int].as_slice(), cig_native::Ty::Int)
    );
    let said = ok(&s.prog(&exe_name("typed"), &["--cig-program"]));
    assert!(said.contains("native code"), "{said}");
    // The same run, with its native code and without.
    let with = s.prog(&exe_name("typed"), &[]);
    assert_eq!(text(&with.stdout), "fib = 6765\n", "{}", text(&with.stderr));
    let mut c = Command::new(s.exe("typed"));
    s.env(&mut c);
    let without = c.env("CIG_NATIVE", "0").output().unwrap();
    assert_eq!(text(&without.stdout), "fib = 6765\n");
    // --json says how many, and why each of the others was left.
    let json = ok(&s.cc(&[
        "build",
        "typed.cig",
        "--stage",
        "c",
        "--json",
        "-o",
        &exe_name("j"),
    ]));
    let j: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
    assert_eq!(j["stage"], "c", "{j}");
    let n = &j["native"];
    assert_eq!(
        (&n["compiled"], &n["left"], &n["why"]),
        (
            &1.into(),
            &1.into(),
            &serde_json::json!(["`label`: line 5: a string"])
        ),
        "{j}"
    );
    // One entry (`fib`), and no body: the script has no loop. `label`'s
    // own code would not run faster as machine code (it was weighed);
    // `fib` is not weighed for a body at all, since every call of it
    // goes to its typed entry.
    assert_eq!(
        (&n["top"], &n["bodies"], &n["typed"], &n["weighed"]),
        (&false.into(), &0.into(), &1.into(), &1.into()),
        "{j}"
    );
    assert!(n["bytes"].as_u64().is_some_and(|b| b > 0), "{j}");
    assert_eq!(j["warnings"], serde_json::json!([]), "{j}");
}

/// `--stage c` on a script with nothing that is faster as native code
/// still builds: it makes the stage b program and says why in a note,
/// alone and as one script of a folder. On a script that does not lower
/// it is refused, as `--stage b` is.
#[test]
fn stage_c_says_why_a_script_has_no_native_code() {
    let s = Sandbox::new();
    // No loop, no function.
    s.write("plain.cig", "exhale \"hi\"\n");
    // A loop that prints: every turn is the interpreter's anyway.
    s.write(
        "walk.cig",
        "roll xs = [1, 2, 3]\nfor x in xs {\n  exhale x\n}\n",
    );
    // A function on a string.
    s.write(
        "text.cig",
        "pull greet(name) { snuff \"hi ${name}\" }\nexhale greet(\"you\")\n",
    );
    s.write(
        "packs.cig",
        "pack { root() }\npull root() {\n  snuff \".\"\n}\nexhale \"packed\"\n",
    );
    if !NATIVE {
        // No script gets native code here: the target is why, before
        // the script is looked at.
        refused_here(&s.cc(&["build", "plain.cig", "--stage", "c"]));
        refused_here(&s.cc(&["build", "packs.cig", "--stage", "c"]));
        return;
    }
    for (script, why, said) in [
        (
            "plain",
            "it has no loop and no function, so native code has nothing to add",
            "hi\n",
        ),
        (
            "walk",
            "none of its loops would run faster as native code, and it has no function",
            "1\n2\n3\n",
        ),
        (
            "text",
            "it has no loop, and none of its functions has native code of its own (`greet`: it is called with a string)",
            "hi you\n",
        ),
    ] {
        let built = s.cc(&["build", &format!("{script}.cig"), "--stage", "c"]);
        let (out, err) = (ok(&built), text(&built.stderr));
        assert!(out.contains("stage b)") && !out.contains("native"), "{out}");
        assert!(
            err.contains(&format!("note: {script}.cig is a stage b program: {why}\n")),
            "{err}"
        );
        assert_eq!(
            record_of(&s.exe(script)).stage,
            cigscript::program::Stage::B
        );
        assert_eq!(text(&s.prog(&exe_name(script), &[]).stdout), said);
    }
    // --json prints no note: its record carries it.
    let built = s.cc(&[
        "build",
        "walk.cig",
        "--stage",
        "c",
        "--json",
        "-o",
        &exe_name("j"),
    ]);
    assert_eq!(text(&built.stderr), "");
    let j: serde_json::Value = serde_json::from_str(ok(&built).trim()).unwrap();
    assert_eq!(
        (&j["stage"], &j["native"]),
        (&"b".into(), &serde_json::Value::Null),
        "{j}"
    );
    let notes = j["warnings"].as_array().expect("its warnings");
    assert_eq!(notes.len(), 1, "{j}");
    assert!(
        notes[0]
            .as_str()
            .unwrap()
            .starts_with("note: walk.cig is a stage b program: "),
        "{j}"
    );
    // A folder with one such script builds whole: the note is the
    // compiler's answer about that script, not a failure of the build.
    s.write("proj/typed.cig", TYPED);
    s.write("proj/plain.cig", "exhale \"hi\"\n");
    let built = s.cc(&["build", "proj", "--stage", "c"]);
    let (out, err) = (ok(&built), text(&built.stderr));
    assert!(
        out.contains("stage c)") && out.contains("stage b)"),
        "{out}"
    );
    assert!(
        err.contains("plain.cig is a stage b program: it has no loop and no function"),
        "{err}"
    );
    for (program, stage) in [("typed", "c"), ("plain", "b")] {
        let at = s.path().join("proj/bin").join(exe_name(program));
        assert_eq!(record_of(&at).stage.as_str(), stage, "{program}");
    }
    let refused = s.cc(&["build", "packs.cig", "--stage", "c", "-o", "nope"]);
    assert_eq!(refused.status.code(), Some(3));
    let err = text(&refused.stderr);
    assert!(err.contains("E1010"), "{err}");
    assert!(
        err.contains("packs.cig cannot be a stage c program: "),
        "{err}"
    );
    assert!(!s.path().join("nope").exists());
}

/// A loop whose work is arithmetic gets native code where it stands, the
/// top level included: a body, entered at the loop. The program runs
/// the same with it and without, the step budget stops both on the
/// same step, and `verify` holds the body to a fresh compile.
#[test]
fn a_loop_of_arithmetic_gets_a_body_and_the_program_runs_the_same() {
    let s = Sandbox::new();
    s.write(
        "top.cig",
        "roll t = 0\nfor i in 0..1000 {\n  t += i\n}\nexhale t\n",
    );
    let built = s.cc(&["build", "top.cig", "--stage", "c"]);
    if !NATIVE {
        refused_here(&built);
        return;
    }
    let out = ok(&built);
    assert!(
        out.contains("stage c)") && out.contains("\n  native the top level compiled\n"),
        "{out}"
    );
    // One body, the top level's, entered at the loop's start, and no
    // entry: the rule a build uses.
    let native = section_of(&s, "top", "native");
    let t = cig_native::Tables::parse(&native).expect("its tables");
    assert_eq!(
        (t.entries.len(), t.bodies.len(), t.rule),
        (0, 1, cig_native::Rule::Loops)
    );
    assert_eq!(t.bodies[0].func, 0);
    assert_eq!(t.bodies[0].resumes.len(), 1, "{:?}", t.bodies[0].resumes);
    assert!(t.bodies[0].resumes[0] > 0, "the loop, not the start");
    let said = ok(&s.prog(&exe_name("top"), &["--cig-program"]));
    assert!(said.contains("1 body for "), "{said}");
    // With its native code and without: the same answer, and the same
    // stop at every budget tried, by what is printed and how it exits.
    let run = |native: bool, args: &[&str]| {
        let mut c = Command::new(s.exe("top"));
        s.env(&mut c);
        if !native {
            c.env("CIG_NATIVE", "0");
        }
        let o = c.args(args).output().unwrap();
        (o.status.code(), text(&o.stdout), text(&o.stderr))
    };
    assert_eq!(run(true, &[]).1, "499500\n");
    for budget in ["1", "2", "50", "999", "2003", "2004", "100000"] {
        assert_eq!(
            run(true, &["--max-steps", budget]),
            run(false, &["--max-steps", budget]),
            "--max-steps {budget}"
        );
    }
    assert_ne!(run(true, &["--max-steps", "50"]).0, Some(0));
    // --json: the top level has a body, and nothing else has native code.
    let json = ok(&s.cc(&[
        "build",
        "top.cig",
        "--stage",
        "c",
        "--json",
        "-o",
        &exe_name("j"),
    ]));
    let j: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
    let n = &j["native"];
    assert_eq!(
        (
            &n["top"],
            &n["bodies"],
            &n["typed"],
            &n["compiled"],
            &n["left"],
            &n["weighed"]
        ),
        (
            &true.into(),
            &1.into(),
            &0.into(),
            &0.into(),
            &0.into(),
            &0.into()
        ),
        "{j}"
    );
    // verify compiles the script again and holds the body to it.
    let checked = s.cc(&["verify", &exe_name("top"), "--runtime", RT, "--json"]);
    assert_eq!(
        differing(&checked),
        Vec::<String>::new(),
        "{}",
        ok(&checked)
    );
    let (verdict, said) = part_of(&checked, "section native");
    assert_eq!(verdict, "ok");
    assert!(
        said.contains(" bytes, 1 body, and is what its source compiles to at -O1 for "),
        "{said}"
    );
    // One byte of the body changed, every hash made good: verify names it.
    let mut changed = native.clone();
    let code_len = t.code_len as usize;
    changed[code_len / 2] ^= 0x01;
    with_native(&s, "top", changed, "changed");
    let checked = s.cc(&["verify", &exe_name("changed"), "--runtime", RT, "--json"]);
    assert_eq!(differing(&checked), ["section native"]);
}

/// `stdin()` has read all there is when it finds that it's no text. Machine code has the
/// runtime run such an instruction. Where that raised, it had it run once more, and then there
/// was nothing left to read: an empty text, and no error. So it is with a file that's a pipe.
#[test]
fn an_instruction_that_raises_runs_once() {
    let s = Sandbox::new();
    // The error ends the function, and the script.
    let ends = "pull sums(n) {
  roll t = 0
  for i in 0..n {
    t += i * 3 + i % 7
    t += i * i + i % 5
    stick text = stdin()
    t += i * 5 + len(text)
  }
  snuff t
}
exhale sums(3)
";
    // The loop catches it. In the next turn there is nothing to read.
    let caught = "roll t = 0
for i in 0..2 {
  try {
    t += i * 3 + i % 7
    t += i * i + i % 5
    stick text = stdin()
    t += i * 5 + i % 3
    exhale i, \"read\", len(text), t
  } ashtray e {
    exhale i, e.message
  }
}
";
    let error = ": stream did not contain valid UTF-8";
    let shown = format!("0 stdin{error}\n1 read 0 12\n");
    let mut scripts = vec![
        ("ends", ends.to_string(), 1, ""),
        ("caught", caught.to_string(), 0, &shown),
    ];
    if cfg!(unix) {
        let file = ends.replace("stdin()", "fs.read_text(\"/dev/stdin\")");
        scripts.push(("file", file, 1, ""));
    }
    for (name, script, code, shown) in scripts {
        s.write(&format!("{name}.cig"), &script);
        ok(&s.cc(&["build", &format!("{name}.cig")]));
        if NATIVE {
            let native = section_of(&s, name, "native");
            let t = cig_native::Tables::parse(&native).expect("its tables");
            assert_eq!(t.bodies.len(), 1, "{name}: the loop has machine code");
        }
        for native in ["1", "0"] {
            let mut c = Command::new(s.exe(name));
            s.env(&mut c);
            let c = c.env("CIG_NATIVE", native).stdin(Stdio::piped());
            let c = c.stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut run = c.spawn().unwrap();
            let mut input = run.stdin.take().unwrap();
            input.write_all(b"a line\nthen \xff\xfe\n").unwrap();
            drop(input);
            let out = run.wait_with_output().unwrap();
            let said = text(&out.stderr);
            let what = format!("{name}, CIG_NATIVE={native}: {said}");
            assert_eq!(
                (out.status.code(), text(&out.stdout).as_str()),
                (Some(code), shown),
                "{what}"
            );
            assert!(code == 0 || said.contains(error), "{what}");
        }
    }
}

/// A loop that reads and writes a list of numbers by an int gets a body
/// too: the list's elements are read where they lie. The program runs
/// the same with its native code and without, at every budget tried,
/// and when the list holds something machine code may not copy.
#[test]
fn a_loop_over_a_list_of_numbers_gets_a_body_and_the_program_runs_the_same() {
    let s = Sandbox::new();
    // A sieve to 200: reads and writes of one list by an int, in a
    // loop inside a loop. Then the same list with a string in it.
    s.write(
        "sieve.cig",
        "roll is = []\nfor i in 0..201 {\n  is.push(true)\n}\nroll p = 2\nwhile p * p <= 200 {\n  if is[p] {\n    roll m = p * p\n    while m <= 200 {\n      is[m] = false\n      m += p\n    }\n  }\n  p += 1\n}\nroll c = 0\nroll i = 2\nwhile i <= 200 {\n  if is[i] { c += 1 }\n  i += 1\n}\nexhale c\nis[7] = \"seven\"\nroll w = 0\nroll j = 2\nwhile j <= 200 {\n  if is[j] { w += 1 }\n  j += 1\n}\nexhale w, is[7]\n",
    );
    let built = s.cc(&["build", "sieve.cig", "--stage", "c"]);
    if !NATIVE {
        refused_here(&built);
        return;
    }
    let out = ok(&built);
    assert!(
        out.contains("stage c)") && out.contains("\n  native the top level compiled\n"),
        "{out}"
    );
    let said = ok(&s.prog(&exe_name("sieve"), &[]));
    assert_eq!(said, "46\n46 seven\n");
    let run = |native: bool, args: &[&str]| {
        let mut c = Command::new(s.exe("sieve"));
        s.env(&mut c);
        if !native {
            c.env("CIG_NATIVE", "0");
        }
        let o = c.args(args).output().unwrap();
        (o.status.code(), text(&o.stdout), text(&o.stderr))
    };
    for budget in ["1", "200", "205", "450", "700", "1500", "100000"] {
        assert_eq!(
            run(true, &["--max-steps", budget]),
            run(false, &["--max-steps", budget]),
            "--max-steps {budget}"
        );
    }
}

/// A program built with a body for every function (the compiler's test
/// build) records that, and `verify` compiles it again the same way:
/// the rule is the section's, not the environment's.
#[test]
fn verify_compiles_a_program_again_by_the_rule_it_records() {
    if !NATIVE {
        return;
    }
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    s.env(&mut c);
    ok(&c
        .args(["build", "typed.cig", "--stage", "c"])
        .env("CIGCOMPILE_BODIES", "every")
        .output()
        .unwrap());
    let t = cig_native::Tables::parse(&section_of(&s, "typed", "native")).unwrap();
    assert_eq!(t.rule, cig_native::Rule::Every);
    // The top level, `fib` and `label`: each has a body, and `fib` its
    // entry beside it.
    assert_eq!((t.bodies.len(), t.entries.len()), (3, 1));
    assert_eq!(
        text(&s.prog(&exe_name("typed"), &[]).stdout),
        "fib = 6765\n"
    );
    // Verified with nothing in the environment.
    let checked = s.cc(&["verify", &exe_name("typed"), "--runtime", RT, "--json"]);
    assert_eq!(
        differing(&checked),
        Vec::<String>::new(),
        "{}",
        ok(&checked)
    );
    let (_, said) = part_of(&checked, "section native");
    assert!(
        said.contains(" bytes, 3 bodies and 1 entry, and is what"),
        "{said}"
    );
}

/// `--backend` says what makes the machine code, and `CIG_BACKEND` where
/// it is not given. The program's record names it, `verify` compiles again
/// with it, and the program of each runs as the script does. A name there is
/// none of is refused before a runtime is looked for.
#[test]
fn a_back_end_is_chosen_and_the_program_names_it() {
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    let run = |args: &[&str], by: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
        s.env(&mut c);
        let c = c.args(["build", "typed.cig"]).args(args);
        c.env("CIG_BACKEND", by).output().expect("run cigcompile")
    };
    let refused = run(&["-o", "other"], "llvm");
    let err = text(&refused.stderr);
    assert_eq!(refused.status.code(), Some(3), "{err}");
    let why = "CIG_BACKEND is `llvm`, and this cigcompile has cranelift and flint";
    assert!(err.contains(why) && !err.contains("E1001"), "{err}");
    assert!(!s.path().join("other").exists());
    // What cig Flint was called before it had a name says the name, and what
    // to type where it was typed. It is in no list of what there is.
    let flag = ["-o", "other", "--backend", "own"];
    for (args, by, instead) in [
        (&flag[..], "", "type --backend flint"),
        (&flag[..2], "own", "set CIG_BACKEND=flint"),
    ] {
        let refused = run(args, by);
        let err = text(&refused.stderr);
        assert_eq!(refused.status.code(), Some(3), "{err}");
        let why = "the back end `own` is called `flint` now";
        assert!(err.contains(why) && err.contains(instead), "{err}");
        assert!(!s.path().join("other").exists());
    }
    let help = text(&s.cc(&["build", "--help"]).stdout);
    let names = "[possible values: auto, flint, cranelift]";
    assert!(help.contains(names), "{help}");
    let Some(here) = cig_native::Arch::host().filter(|_| NATIVE) else {
        // A program with no machine code names nothing that made some.
        ok(&run(&["--backend", "cranelift"], ""));
        assert_eq!(record_of(&s.exe("typed")).backend, None);
        return;
    };
    let taken = cig_codegen::BackEnd::auto(here).name();
    for by in cig_codegen::BackEnd::ALL {
        let (name, program) = (by.name(), exe_name(&format!("by-{}", by.name())));
        let json = ok(&run(&["--backend", name, "-o", &program, "--json"], ""));
        let j: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
        assert_eq!(j["backend"], name, "{j}");
        let recorded = |p: &str| record_of(&s.path().join(p)).backend;
        assert_eq!(recorded(&program).as_deref(), Some(name));
        assert_eq!(text(&s.prog(&program, &[]).stdout), "fib = 6765\n");
        let checked = s.cc(&["verify", &program, "--runtime", RT, "--json"]);
        assert_eq!(differing(&checked), Vec::<String>::new());
        let (_, said) = part_of(&checked, "record");
        assert!(
            said.contains(&format!(", machine code by {name}")),
            "{said}"
        );
        let (verdict, said) = part_of(&checked, "section native");
        assert_eq!(verdict, "ok", "{said}");
        // The environment says it too, the flag goes before it, and a
        // program at the same place is made anew by another back end.
        let one = exe_name("one");
        ok(&run(&["-o", &one], name));
        let bytes = |p: &str| fs::read(s.path().join(p)).unwrap();
        assert!(
            bytes(&one) == bytes(&program),
            "{name} from the environment"
        );
        ok(&run(&["-o", &one, "--backend", "auto"], name));
        assert_eq!(recorded(&one).as_deref(), Some(taken));
    }
}

/// No memory of a running stage c program is both writable and
/// executable: its native code is mapped from its own file, read and
/// execute, and never changed (#32, #40).
#[cfg(target_os = "linux")]
#[test]
fn a_running_stage_c_program_has_no_memory_that_is_writable_and_executable() {
    if !NATIVE {
        return;
    }
    let s = Sandbox::new();
    // A loop that enters its body, then the process's own memory map.
    s.write(
        "maps.cig",
        "roll t = 0\nfor i in 0..1000 {\n  t += i\n}\nexhale t\nexhale fs.read_text(\"/proc/self/maps\")\n",
    );
    let out = ok(&s.cc(&["build", "maps.cig", "--stage", "c"]));
    assert!(out.contains("native the top level compiled"), "{out}");
    let bytes = fs::read(s.exe("maps")).unwrap();
    let l = layout(&bytes);
    let (_, native) = l.sections.iter().find(|(i, _)| i == "native").unwrap();
    let ran = s.prog(&exe_name("maps"), &[]);
    let said = text(&ran.stdout);
    assert!(said.starts_with("499500\n"), "{said} {}", text(&ran.stderr));
    let mut mapped = false;
    for line in said.lines().skip(1) {
        let mut f = line.split_whitespace();
        let (Some(_), Some(perms), Some(offset)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        assert!(
            !(perms.contains('w') && perms.contains('x')),
            "writable and executable: {line}"
        );
        // The section's code, from the program's own file at the
        // section's offset: read and execute, private.
        if perms == "r-xp"
            && u64::from_str_radix(offset, 16) == Ok(native.start as u64)
            && line.ends_with("maps")
        {
            mapped = true;
        }
    }
    assert!(
        mapped,
        "the native code is not mapped from the file:\n{said}"
    );
}

/// The stage c program at `program` with `native` as its native section:
/// written as a build writes it, every hash made good.
fn with_native(s: &Sandbox, program: &str, native: Vec<u8>, out: &str) {
    let bytes = fs::read(s.exe(program)).unwrap();
    let l = layout(&bytes);
    let r = record_of(&s.exe(program));
    let part = |id: &str| {
        let (_, at) = l.sections.iter().find(|(i, _)| i == id).unwrap();
        bytes[at.clone()].to_vec()
    };
    let source = String::from_utf8(part("source")).unwrap();
    let mut b = cigscript::program::Build::new(&r.name, &r.file, &source, &r.compiler, &r.target);
    b.stage = r.stage;
    b.opt = r.opt.clone();
    for (id, version, required, body) in [
        (
            "bytecode",
            cigscript::cig_bytecode::FORMAT_VERSION,
            true,
            part("bytecode"),
        ),
        ("native", cig_native::VERSION as u16, false, native),
    ] {
        b.sections.push(cigscript::program::Section {
            id: id.to_string(),
            version,
            encoding: cigscript::program::Encoding::Stored,
            required,
            bytes: body,
        });
    }
    fs::write(
        s.exe(out),
        cigscript::program::append2(&bytes[..l.p], &b).unwrap(),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(s.exe(out), fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A program's section, by its id.
fn section_of(s: &Sandbox, program: &str, id: &str) -> Vec<u8> {
    let bytes = fs::read(s.exe(program)).unwrap();
    let l = layout(&bytes);
    let (_, at) = l.sections.iter().find(|(i, _)| i == id).unwrap();
    bytes[at.clone()].to_vec()
}

/// What `verify --json` says of one part: its verdict and its words.
fn part_of(out: &Output, part: &str) -> (String, String) {
    let json: serde_json::Value = serde_json::from_str(text(&out.stdout).trim())
        .unwrap_or_else(|_| panic!("verify --json: {}", text(&out.stdout)));
    let p = json["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["part"] == part)
        .unwrap_or_else(|| panic!("no part `{part}`: {json}"));
    (
        p["verdict"].as_str().unwrap().to_string(),
        p["said"].as_str().unwrap().to_string(),
    )
}

/// A stage c program's native code is held to a fresh compile of its
/// script: `verify` passes the program a build made, and names the
/// native section of one whose machine code was changed and every hash
/// made good again, which no other check can see.
#[test]
fn verify_holds_native_code_to_a_fresh_compile() {
    if !NATIVE {
        return;
    }
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    ok(&s.cc(&["build", "typed.cig", "--stage", "c"]));
    let checked = s.cc(&["verify", &exe_name("typed"), "--runtime", RT, "--json"]);
    assert_eq!(
        differing(&checked),
        Vec::<String>::new(),
        "{}",
        ok(&checked)
    );
    let (verdict, said) = part_of(&checked, "section native");
    assert_eq!(verdict, "ok");
    assert!(
        said.contains(" bytes, 1 entry, and is what its source compiles to at -O1 for "),
        "{said}"
    );
    // The same program with one byte of its machine code changed.
    let mut native = section_of(&s, "typed", "native");
    let code_len = cig_native::Tables::parse(&native).unwrap().code_len as usize;
    native[code_len / 2] ^= 0x01;
    assert!(cig_native::Tables::parse(&native).is_ok(), "it still reads");
    with_native(&s, "typed", native, "changed");
    assert_eq!(
        fs::metadata(s.exe("changed")).unwrap().len(),
        fs::metadata(s.exe("typed")).unwrap().len()
    );
    let checked = s.cc(&["verify", &exe_name("changed"), "--runtime", RT, "--json"]);
    assert_eq!(checked.status.code(), Some(1), "{}", text(&checked.stderr));
    assert_eq!(differing(&checked), ["section native"]);
    let (_, said) = part_of(&checked, "section native");
    assert!(
        said.starts_with("not what its source compiles to at -O1 for ")
            && said.contains("the first difference is at byte "),
        "{said}"
    );
    // Against another script, the bytecode and the native code both differ.
    s.write(
        "other.cig",
        &TYPED.replace("fib(n - 1) + fib(n - 2)", "fib(n - 1) + fib(n - 2) + 0"),
    );
    let other = s.cc(&[
        "verify",
        &exe_name("typed"),
        "--runtime",
        RT,
        "--script",
        "other.cig",
        "--json",
    ]);
    let parts = differing(&other);
    assert!(
        parts.contains(&"section native".to_string())
            && parts.contains(&"section bytecode".to_string()),
        "{parts:?}"
    );
    // A section that does not read is damaged: the program runs its
    // bytecode, and verify names it.
    let mut broken = section_of(&s, "typed", "native");
    let at = broken.len() - 80;
    broken[at] ^= 0xff;
    with_native(&s, "typed", broken, "broken");
    assert_eq!(
        text(&s.prog(&exe_name("broken"), &[]).stdout),
        "fib = 6765\n"
    );
    let checked = s.cc(&["verify", &exe_name("broken"), "--runtime", RT, "--json"]);
    assert_eq!(differing(&checked), ["section native"]);
    let (_, said) = part_of(&checked, "section native");
    assert!(said.starts_with("damaged: it does not read: "), "{said}");
}

/// The native code is what runs. Two scripts with one function each,
/// of the same shape and another result: the first's program given the
/// second's native code, relabeled as its own, gives the second's
/// answer where native code runs and its own where it does not. That is
/// what a stage c program's native code is trusted with, and `verify`
/// names it; the same code under its own label is refused by the
/// program itself.
#[test]
fn a_stage_c_program_runs_its_native_code_and_verify_answers_for_it() {
    if !NATIVE {
        return;
    }
    let s = Sandbox::new();
    // A function long enough that its typed entry pays for the call
    // into it: a shorter one gets none under the plan's rule, and the
    // program would have no native code to tell apart.
    let shape = |first: u8| {
        format!(
            "pull f(n) {{\n  roll a = n + {first}\n  roll b = a + a\n  roll c = b - a\n  \
             roll d = c + c\n  roll e = d - c\n  snuff e + a - c\n}}\nexhale f(1)\n"
        )
    };
    s.write("one.cig", &shape(1));
    s.write("two.cig", &shape(2));
    for script in ["one", "two"] {
        let out = ok(&s.cc(&["build", &format!("{script}.cig"), "--stage", "c"]));
        assert!(out.contains("native 1 function compiled\n"), "{out}");
    }
    assert_eq!(text(&s.prog(&exe_name("one"), &[]).stdout), "2\n");
    assert_eq!(text(&s.prog(&exe_name("two"), &[]).stdout), "3\n");
    let without = |exe: &str| {
        let mut c = Command::new(s.exe(exe));
        s.env(&mut c);
        text(&c.env("CIG_NATIVE", "0").output().unwrap().stdout)
    };
    // The second's code as it is: it names the second's bytecode, so
    // the first's program does not load it, and runs its bytecode.
    let theirs = section_of(&s, "two", "native");
    with_native(&s, "one", theirs.clone(), "foreign");
    assert_eq!(text(&s.prog(&exe_name("foreign"), &[]).stdout), "2\n");
    let checked = s.cc(&["verify", &exe_name("foreign"), "--runtime", RT, "--json"]);
    assert_eq!(differing(&checked), ["section native"]);
    assert_eq!(
        part_of(&checked, "section native").1,
        "it was not compiled from this program's bytecode: the module hash it names is another's"
    );
    // Relabeled as the first's own: it loads, and it is what runs.
    let mut relabeled = cig_native::Section::parse(&theirs).unwrap();
    relabeled.module = cig_native::Section::parse(&section_of(&s, "one", "native"))
        .unwrap()
        .module;
    with_native(&s, "one", relabeled.to_bytes().unwrap(), "relabeled");
    assert_eq!(
        text(&s.prog(&exe_name("relabeled"), &[]).stdout),
        "3\n",
        "the native code runs"
    );
    assert_eq!(without("relabeled"), "2\n", "the bytecode is the script's");
    assert_eq!(without("one"), "2\n");
    let checked = s.cc(&["verify", &exe_name("relabeled"), "--runtime", RT, "--json"]);
    assert_eq!(checked.status.code(), Some(1));
    assert_eq!(differing(&checked), ["section native"]);
    assert!(
        part_of(&checked, "section native")
            .1
            .starts_with("not what its source compiles to at -O1 for "),
        "{}",
        text(&checked.stdout)
    );
}

/// `--stage c` on a runtime that runs no stage c program is refused
/// (E1011): the message names the script, the runtime and what it runs,
/// and the hint the ways that work. Nothing is written: no new program,
/// nothing over an older one, and no program of a folder.
#[test]
fn stage_c_on_a_runtime_that_does_not_run_it_is_refused_and_nothing_is_written() {
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    let old = a_runtime_without_stage_c(&s);
    let at = fs::canonicalize(&old).unwrap();
    let old = old.to_str().unwrap();
    // An older program at --out: what no flag makes on this runtime.
    let kept = s.exe("kept");
    ok(&s.cc(&[
        "build",
        "typed.cig",
        "--runtime",
        old,
        "-o",
        &exe_name("kept"),
    ]));
    let before = fs::read(&kept).unwrap();
    let mtime = fs::metadata(&kept).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    for out in [exe_name("kept"), exe_name("new")] {
        let refused = s.cc(&[
            "build",
            "typed.cig",
            "--stage",
            "c",
            "--runtime",
            old,
            "-o",
            &out,
        ]);
        let err = text(&refused.stderr);
        assert_eq!(refused.status.code(), Some(3), "{err}");
        assert_eq!(text(&refused.stdout), "", "{err}");
        assert!(
            err.contains("E1011") && err.contains("typed.cig cannot be a stage c program: "),
            "{err}"
        );
        if NATIVE {
            assert!(
                err.contains(&format!(
                    "its runtime, cig {} at {}, runs stages a and b, not stage c\n",
                    cigscript::VERSION,
                    at.display()
                )),
                "{err}"
            );
            assert!(
                err.contains("that runs stage c with --runtime (cig-runtime, built for ")
                    && err.contains(
                        ", or leave out --stage c for a stage b program, the best this runtime runs\n"
                    ),
                "{err}"
            );
            // `cigcompile fetch` is a way only when what it keeps runs
            // stage c.
            assert_eq!(
                err.contains("cigcompile fetch"),
                pinned_stages().contains('c'),
                "{err}"
            );
        } else {
            assert!(err.contains("native code is built for Linux"), "{err}");
        }
    }
    assert!(!s.exe("new").exists());
    assert_eq!(fs::read(&kept).unwrap(), before);
    assert_eq!(fs::metadata(&kept).unwrap().modified().unwrap(), mtime);
    // A folder: the first script is named, and no program is written.
    s.write("proj/a.cig", TYPED);
    s.write("proj/b.cig", "exhale 1\n");
    let refused = s.cc(&["build", "proj", "--stage", "c", "--runtime", old]);
    let err = text(&refused.stderr);
    assert_eq!(refused.status.code(), Some(3), "{err}");
    assert!(
        err.contains("E1011") && err.contains("a.cig cannot be a stage c program: "),
        "{err}"
    );
    assert!(!s.path().join("proj/bin").exists());
    // --json: the refusal is one object, with the code.
    let refused = s.cc(&[
        "--json",
        "build",
        "typed.cig",
        "--stage",
        "c",
        "--runtime",
        old,
        "-o",
        &exe_name("new"),
    ]);
    assert_eq!(refused.status.code(), Some(3));
    let said = text(&refused.stderr) + &text(&refused.stdout);
    let j: serde_json::Value = serde_json::from_str(said.trim()).unwrap();
    assert_eq!(j["code"], "E1011", "{j}");
    assert!(!s.exe("new").exists());
}

/// A runtime of the pinned version that reads another bytecode than this
/// compiler writes: cig's release, for a cigcompile built from its source
/// between two releases of cig. It cannot run a program that carries
/// bytecode, so with no flag the program is a stage a one that works, with
/// one note that says why and names the runtime that gives more; `--stage
/// b` and `--stage c` are refused (E1012), and nothing is written.
#[test]
fn a_runtime_that_reads_another_bytecode_gets_no_program_it_cannot_run() {
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    let other = a_runtime_that_reads_another_bytecode(&s);
    let at = fs::canonicalize(&other).unwrap();
    let other = other.to_str().unwrap();
    let why = format!(
        "its runtime, cig {} at {}, reads bytecode {}, and this cigcompile writes {BYTECODE}",
        cigscript::VERSION,
        at.display(),
        BYTECODE - 1
    );
    let built = s.cc(&["build", "typed.cig", "--runtime", other]);
    let (out, err) = (ok(&built), text(&built.stderr));
    assert!(out.contains("stage a)") && !out.contains("native"), "{out}");
    assert_eq!(
        record_of(&s.exe("typed")).stage,
        cigscript::program::Stage::A
    );
    assert_eq!(
        text(&s.prog(&exe_name("typed"), &[]).stdout),
        "fib = 6765\n"
    );
    let notes: Vec<&str> = err.lines().filter(|l| l.starts_with("note:")).collect();
    assert_eq!(notes.len(), 1, "{err}");
    assert!(
        notes[0].starts_with(&format!(
            "note: typed.cig is a stage a program: {why}; for a faster one, pass the cig this cigcompile was built with, with --runtime (cig-runtime, built for "
        )),
        "{err}"
    );
    // Asked for, a stage it cannot run is refused before anything is
    // written, for a file and for a folder.
    s.write("proj/a.cig", TYPED);
    for stage in ["b", "c"] {
        let refused = s.cc(&[
            "build",
            "typed.cig",
            "--stage",
            stage,
            "--runtime",
            other,
            "-o",
            &exe_name("new"),
        ]);
        let err = text(&refused.stderr);
        assert_eq!(refused.status.code(), Some(3), "{err}");
        assert!(!s.exe("new").exists());
        // A machine that loads no native code says that of stage c.
        if stage == "b" || NATIVE {
            assert!(
                err.contains("E1012")
                    && err.contains(&format!(
                        "typed.cig cannot be a stage {stage} program: {why}\n"
                    ))
                    && err.contains(&format!(
                        ", or leave out --stage {stage} for a stage a program, the one this runtime runs\n"
                    )),
                "{err}"
            );
        }
        let folder = s.cc(&["build", "proj", "--stage", stage, "--runtime", other]);
        assert_eq!(folder.status.code(), Some(3), "{}", text(&folder.stderr));
        assert!(!s.path().join("proj/bin").exists());
    }
    // `--stage a` is what it is on every runtime: no note.
    let asked = s.cc(&["build", "typed.cig", "--stage", "a", "--runtime", other]);
    ok(&asked);
    assert!(!text(&asked.stderr).contains("note:"));
    // `targets` says so of this machine, where that is its runtime.
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    s.env(&mut c);
    let said = c
        .env("CIGCOMPILE_RUNTIME", other)
        .args(["--json", "targets"])
        .output()
        .unwrap();
    for t in ok(&said).lines() {
        let t: serde_json::Value = serde_json::from_str(t).unwrap();
        if t["this_machine"] == true {
            assert_eq!(t["stage"], "a", "{t}");
        }
    }
}

/// With no flag, a runtime that runs no stage c program gets the stage b
/// program. Where this machine loads native code and the script has
/// something to compile, one note says the runtime is why and names a
/// way to get native code, and that way works. A script with nothing to
/// compile, and a machine that loads no native code, are said nothing.
#[test]
fn no_flag_on_a_runtime_that_does_not_run_stage_c_is_stage_b_and_the_note_names_a_way_that_works() {
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    s.write("plain.cig", "exhale \"hi\"\n");
    let old = a_runtime_without_stage_c(&s);
    let at = fs::canonicalize(&old).unwrap();
    let old = old.to_str().unwrap();
    let notes = |err: &str| err.lines().filter(|l| l.starts_with("note:")).count();
    let built = s.cc(&["build", "typed.cig", "--runtime", old]);
    let (out, err) = (ok(&built), text(&built.stderr));
    assert!(out.contains("stage b)") && !out.contains("native"), "{out}");
    assert_eq!(
        record_of(&s.exe("typed")).stage,
        cigscript::program::Stage::B
    );
    assert_eq!(
        text(&s.prog(&exe_name("typed"), &[]).stdout),
        "fib = 6765\n"
    );
    if NATIVE {
        assert_eq!(notes(&err), 1, "{err}");
        assert!(
            err.contains(&format!(
                "note: typed.cig is a stage b program: its runtime, cig {} at {}, runs stages a and b, not stage c; for native code, ",
                cigscript::VERSION,
                at.display()
            )),
            "{err}"
        );
        assert!(
            err.contains("that runs stage c with --runtime (cig-runtime, built for "),
            "{err}"
        );
        // `cigcompile fetch` is a way only when what it keeps runs stage
        // c (the line, not the warning about a dynamically linked cig).
        let note = err.lines().find(|l| l.starts_with("note:")).unwrap();
        assert_eq!(
            note.contains("cigcompile fetch"),
            pinned_stages().contains('c'),
            "{note}"
        );
        // The way it names: this build's cig-runtime, with --runtime.
        let with = s.cc(&["build", "typed.cig", "--runtime", RT]);
        let out = ok(&with);
        assert!(out.contains("stage c)"), "{out}");
        assert_eq!(notes(&text(&with.stderr)), 0);
        assert_eq!(
            text(&s.prog(&exe_name("typed"), &[]).stdout),
            "fib = 6765\n"
        );
    } else {
        assert_eq!(notes(&err), 0, "{err}");
    }
    // --json carries the note, and prints none.
    let built = s.cc(&[
        "build",
        "typed.cig",
        "--runtime",
        old,
        "--json",
        "-o",
        &exe_name("j"),
    ]);
    assert_eq!(notes(&text(&built.stderr)), 0);
    let j: serde_json::Value = serde_json::from_str(ok(&built).trim()).unwrap();
    assert_eq!(j["stage"], "b", "{j}");
    let carried = j["warnings"].as_array().expect("its warnings");
    assert_eq!(carried.len(), usize::from(NATIVE), "{j}");
    // Nothing to compile: no runtime would give this script native
    // code, so nothing is said.
    let built = s.cc(&["build", "plain.cig", "--runtime", old]);
    let (out, err) = (ok(&built), text(&built.stderr));
    assert!(out.contains("stage b)"), "{out}");
    assert_eq!(notes(&err), 0, "{err}");
}

/// `--stage c` for a target that loads no native code is refused (E1011)
/// before its runtime is looked for: with none kept and the network
/// forbidden, the build says E1011, not that a runtime is missing, and
/// keeps nothing.
#[test]
fn stage_c_for_a_target_without_native_code_is_refused_before_anything_is_fetched() {
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    let run = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
        s.env(&mut c);
        c.env_remove("CIGCOMPILE_RUNTIME")
            .args(args)
            .output()
            .expect("run cigcompile")
    };
    for triple in ["aarch64-pc-windows-msvc", "armv7-unknown-linux-musleabihf"] {
        let refused = run(&[
            "build",
            "typed.cig",
            "--stage",
            "c",
            "--target",
            triple,
            "-o",
            "other",
        ]);
        let err = text(&refused.stderr);
        assert_eq!(refused.status.code(), Some(3), "{err}");
        assert!(
            err.contains("E1011")
                && err.contains(&format!(
                    "typed.cig cannot be a stage c program: native code is built for Linux and macOS on x86-64 and aarch64 and for Windows on x86-64, not for {triple}\n"
                )),
            "{err}"
        );
        assert!(
            err.contains(&format!(
                "leave out --stage c: a build for {triple} makes a stage b program"
            )),
            "{err}"
        );
        assert!(
            !err.contains("E1001") && !err.contains("not kept here"),
            "{err}"
        );
        assert!(!s.path().join("other").exists());
        assert!(!s.path().join("home/cigcompile/runtimes").exists());
    }
    // The same build without --stage c gets as far as its runtime, which
    // is not kept here (on a machine that is not that target itself).
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let wants = run(&[
            "build",
            "typed.cig",
            "--target",
            "aarch64-apple-darwin",
            "-o",
            "other",
        ]);
        let err = text(&wants.stderr);
        assert!(err.contains("E1001"), "{err}");
    }
}

/// A stage c build that changes nothing says the program is up to date,
/// and no more: the count is a build's that wrote one.
#[test]
fn a_stage_c_build_that_changes_nothing_says_up_to_date() {
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    if !NATIVE {
        refused_here(&s.cc(&["build", "typed.cig", "--stage", "c"]));
        return;
    }
    ok(&s.cc(&["build", "typed.cig", "--stage", "c"]));
    let again = ok(&s.cc(&["build", "typed.cig", "--stage", "c"]));
    assert!(
        again.starts_with("up to date: ") && !again.contains("native"),
        "{again}"
    );
    let json = ok(&s.cc(&["build", "typed.cig", "--stage", "c", "--json"]));
    let j: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
    assert_eq!(
        (&j["written"], &j["native"]),
        (&false.into(), &serde_json::Value::Null),
        "{j}"
    );
    assert_eq!(j["stage"], "c", "{j}");
}

/// The same inputs give the same bytes at stage c too, where there is
/// one (with no flag, everywhere:
/// `the_same_build_twice_gives_the_same_bytes_with_no_flag`).
#[test]
fn the_same_build_twice_gives_the_same_bytes_at_stage_c() {
    if !NATIVE {
        return;
    }
    let s = Sandbox::new();
    s.write("typed.cig", TYPED);
    ok(&s.cc(&["build", "typed.cig", "--stage", "c", "-o", &exe_name("one")]));
    let two = format!("out/two{}", std::env::consts::EXE_SUFFIX);
    ok(&s.cc(&["build", "typed.cig", "--stage", "c", "-o", &two]));
    assert_eq!(
        fs::read(s.exe("one")).unwrap(),
        fs::read(s.path().join(&two)).unwrap()
    );
}

/// The same inputs give the same bytes at either stage, wherever the
/// program is written.
#[test]
fn the_same_build_twice_gives_the_same_bytes_at_both_stages() {
    let s = Sandbox::new();
    s.write(
        "same.cig",
        "roll t = 0\nfor i in 0..10 {\n  t += i\n}\nexhale t\n",
    );
    for stage in ["a", "b"] {
        let one = format!("one-{stage}{}", std::env::consts::EXE_SUFFIX);
        let two = format!("out/two-{stage}{}", std::env::consts::EXE_SUFFIX);
        ok(&s.cc(&["build", "same.cig", "--stage", stage, "-o", &one]));
        ok(&s.cc(&["build", "same.cig", "--stage", stage, "-o", &two]));
        let a = fs::read(s.path().join(&one)).unwrap();
        assert_eq!(a, fs::read(s.path().join(&two)).unwrap(), "stage {stage}");
        assert_eq!(
            record_of(&s.path().join(&one)).stage.as_str(),
            stage,
            "stage {stage}"
        );
    }
    assert_ne!(
        fs::read(s.path().join(exe_name("one-a"))).unwrap(),
        fs::read(s.path().join(exe_name("one-b"))).unwrap()
    );
}

/// With no flag the same inputs give the same bytes, wherever the program
/// is written, and they are the bytes of the stage the build names:
/// asking for that stage makes the same program.
#[test]
fn the_same_build_twice_gives_the_same_bytes_with_no_flag() {
    let s = Sandbox::new();
    s.write(
        "same.cig",
        "roll t = 0\nfor i in 0..10000 {\n  t += i\n}\nexhale t\n",
    );
    s.write("plain.cig", "exhale \"hi\"\n");
    s.write(
        "packs.cig",
        "pack { root() }\npull root() {\n  snuff \".\"\n}\nexhale \"packed\"\n",
    );
    for (script, stage) in [
        ("same", if NATIVE { "c" } else { "b" }),
        ("plain", "b"),
        ("packs", "a"),
    ] {
        let file = format!("{script}.cig");
        let one = s.exe(&format!("one-{script}"));
        let two = s
            .path()
            .join("out")
            .join(exe_name(&format!("two-{script}")));
        let asked = s.exe(&format!("asked-{script}"));
        ok(&s.cc(&["build", &file, "-o", one.to_str().unwrap()]));
        ok(&s.cc(&["build", &file, "-o", two.to_str().unwrap()]));
        let bytes = fs::read(&one).unwrap();
        assert_eq!(bytes, fs::read(&two).unwrap(), "{script}");
        assert_eq!(record_of(&one).stage.as_str(), stage, "{script}");
        ok(&s.cc(&[
            "build",
            &file,
            "--stage",
            stage,
            "-o",
            asked.to_str().unwrap(),
        ]));
        assert_eq!(
            bytes,
            fs::read(&asked).unwrap(),
            "{script}: no flag, and --stage {stage}"
        );
    }
}

/// #37, #12, #40: `--timings` tables the phases (and writes a Chrome trace),
/// `--json-progress` says each step in order, one JSON object a line, and
/// `--sbom` writes a CycloneDX file beside each program that a rebuild
/// leaves byte for byte the same.
#[test]
fn timings_progress_and_sboms_say_what_the_build_did() {
    use sha2::Digest;
    let s = Sandbox::new();
    s.write("proj/a.cig", "exhale 1\n");
    s.write("proj/b.cig", "exhale 2\n");
    let out = s.cc(&[
        "build",
        "proj",
        "--timings=trace.json",
        "--json-progress",
        "--sbom",
    ]);
    ok(&out);
    let err = text(&out.stderr);
    let events: Vec<serde_json::Value> = err
        .lines()
        .filter(|l| l.starts_with('{'))
        .map(|l| serde_json::from_str(l).expect("a progress line is JSON"))
        .collect();
    let kinds: Vec<String> = events
        .iter()
        .filter(|e| e["event"] != "phase")
        .map(|e| e["event"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        kinds,
        ["start", "script", "built", "script", "built", "done"],
        "{err}"
    );
    assert_eq!(events[0]["scripts"], 2);
    assert!(events
        .iter()
        .any(|e| e["event"] == "phase" && e["phase"] == "check"));
    assert!(err.contains("  total"), "{err}");
    let trace: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(s.path().join("trace.json")).unwrap()).unwrap();
    let names: Vec<&str> = trace["traceEvents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    for phase in [
        "read", "check", "assemble", "hash", "write", "sbom", "build",
    ] {
        assert!(
            names.contains(&phase),
            "{phase} not in the trace: {names:?}"
        );
    }
    // The SBOM names the program, its runtime and its script by sha256.
    let prog = s.path().join("proj/bin").join(exe_name("a"));
    let sbom_path = s
        .path()
        .join("proj/bin")
        .join(format!("{}.cdx.json", exe_name("a")));
    let first = fs::read_to_string(&sbom_path).unwrap();
    let sbom: serde_json::Value = serde_json::from_str(&first).unwrap();
    assert_eq!(sbom["bomFormat"], "CycloneDX");
    assert_eq!(sbom["specVersion"], "1.5");
    let program_sha = hex::encode(sha2::Sha256::digest(fs::read(&prog).unwrap()));
    assert_eq!(
        sbom["metadata"]["component"]["hashes"][0]["content"],
        program_sha.as_str()
    );
    let runtime_sha = hex::encode(sha2::Sha256::digest(fs::read(RT).unwrap()));
    assert_eq!(
        sbom["components"][0]["hashes"][0]["content"],
        runtime_sha.as_str()
    );
    let script_sha = hex::encode(sha2::Sha256::digest(b"exhale 1\n"));
    assert_eq!(
        sbom["components"][1]["hashes"][0]["content"],
        script_sha.as_str()
    );
    assert!(
        !first.contains(&*s.path().to_string_lossy()),
        "a build path is in the SBOM"
    );
    // A rebuild that changes nothing writes the same SBOM.
    ok(&s.cc(&["build", "proj", "--sbom"]));
    assert_eq!(fs::read_to_string(&sbom_path).unwrap(), first);
}

/// #41: `targets` says, for each machine, the best stage a build with no
/// flag makes there, how CI proves its programs, and what a program
/// there lacks. The stage is the runtime's a build here would use for
/// this machine, and the pinned release's for every other; `--json` says
/// the same letter in lower case.
#[test]
fn targets_say_the_best_stage_how_ci_proves_them_and_what_is_missing() {
    let s = Sandbox::new();
    let out = ok(&s.cc(&["targets"]));
    let line = |triple: &str| {
        out.lines()
            .find(|l| l.starts_with(triple))
            .unwrap_or_else(|| panic!("{triple}: {out}"))
            .to_string()
    };
    assert!(line("x86_64-unknown-linux-musl").contains("  run on its own runner"));
    assert!(!line("aarch64-unknown-linux-musl").contains("no box"));
    assert!(line("armv7-unknown-linux-musleabihf").contains("built, not run"));
    assert!(line("aarch64-apple-darwin").contains("no box (E777, E763)"));
    assert!(
        out.lines().all(|l| l == l.trim_end()),
        "trailing spaces: {out:?}"
    );
    let json: Vec<serde_json::Value> = ok(&s.cc(&["--json", "targets"]))
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    // Every target, and whether a program for it loads native code.
    let all = [
        ("x86_64-unknown-linux-musl", true),
        ("aarch64-unknown-linux-musl", true),
        ("armv7-unknown-linux-musleabihf", false),
        ("aarch64-apple-darwin", true),
        ("x86_64-apple-darwin", true),
        ("universal2-apple-darwin", false),
        ("x86_64-pc-windows-msvc", true),
        ("aarch64-pc-windows-msvc", false),
        ("x86_64-unknown-freebsd", false),
    ];
    assert_eq!(json.len(), all.len(), "{json:?}");
    let pinned = pinned_stages();
    for (triple, native) in all {
        let j = json
            .iter()
            .find(|t| t["triple"] == triple)
            .unwrap_or_else(|| panic!("{triple}: {json:?}"));
        // This machine's runtime is this build's, which runs stage c;
        // another machine's is the pinned release.
        let runs = |stage| j["this_machine"] == true || pinned.contains(stage);
        let stage = match () {
            _ if native && runs('c') => "c",
            _ if runs('b') => "b",
            _ => "a",
        };
        assert_eq!(j["stage"], stage, "{j}");
        assert!(
            line(triple).contains(&format!(" stage {}  ", stage.to_uppercase())),
            "{}",
            line(triple)
        );
        // The back ends there are for it, the one that is taken first.
        let made_by = match triple {
            _ if native => vec!["flint", "cranelift"],
            _ => Vec::new(),
        };
        assert_eq!(j["backends"], serde_json::json!(made_by), "{j}");
        assert_eq!(j["backend"].as_str(), made_by.first().copied(), "{j}");
        assert!(line(triple).contains(&made_by.join(" or ")));
    }
    let freebsd = json
        .iter()
        .find(|t| t["triple"] == "x86_64-unknown-freebsd")
        .unwrap();
    assert_eq!(freebsd["ci"], "built, not run");
    assert_eq!(freebsd["missing"], "no box (E777, E763)");
    // A runtime here that runs stages a and b: this machine's best is b.
    let old = a_runtime_without_stage_c(&s);
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    s.env(&mut c);
    let with_old = c
        .env("CIGCOMPILE_RUNTIME", &old)
        .args(["--json", "targets"])
        .output()
        .unwrap();
    let here: Vec<serde_json::Value> = ok(&with_old)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .filter(|t: &serde_json::Value| t["this_machine"] == true)
        .collect();
    for t in &here {
        assert_eq!(t["stage"], "b", "{t}");
    }
    assert_eq!(
        here.len(),
        usize::from(json.iter().any(|t| t["this_machine"] == true))
    );
}

/// `fetch` says which stages the runtime it keeps runs, from the file's
/// own bytes. Held where the pinned release's Linux x86-64 asset is on
/// this machine (`CIGCOMPILE_RELEASE_ASSET` names it): kept where `fetch`
/// keeps it, it is found without the network.
#[test]
fn fetch_says_the_stages_the_kept_runtime_runs() {
    let Some(asset) = std::env::var_os("CIGCOMPILE_RELEASE_ASSET") else {
        return;
    };
    let s = Sandbox::new();
    let kept = s
        .path()
        .join("home/cigcompile/runtimes")
        .join(cigscript::VERSION)
        .join("linux-x86_64/cig");
    fs::create_dir_all(kept.parent().unwrap()).unwrap();
    fs::copy(&asset, &kept).unwrap();
    let pinned = pinned_stages();
    let reads = pinned_bytecode();
    let said = match pinned.as_str() {
        "a" => format!(
            "runs stage a (it reads bytecode {reads}, and this cigcompile writes {BYTECODE})"
        ),
        "ab" => "runs stages a and b".to_string(),
        _ => "runs stages a, b and c".to_string(),
    };
    let out = ok(&s.cc(&["fetch", "--target", "x86_64-unknown-linux-musl"]));
    assert!(
        out.starts_with("x86_64-unknown-linux-musl ") && out.ends_with(&format!("cig  {said}\n")),
        "{out}"
    );
    let json = ok(&s.cc(&["--json", "fetch", "--target", "x86_64-unknown-linux-musl"]));
    let j: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
    assert_eq!(j["stages"], pinned.as_str(), "{j}");
    assert_eq!(j["bytecode"], reads, "{j}");
    assert!(
        j["runtime"].as_str().is_some_and(|p| p.ends_with("cig")),
        "{j}"
    );
}

/// #40: `audit` reads a program's hardening from its headers, the rows for
/// its kind of executable, and exits 0 whatever it finds (report only).
#[test]
fn audit_reads_a_programs_hardening() {
    let s = Sandbox::new();
    s.write("hi.cig", "exhale \"hi\"\n");
    ok(&s.cc(&["build", "hi.cig"]));
    let prog = exe_name("hi");
    let out = ok(&s.cc(&["audit", &prog]));
    let (kind, rows): (&str, &[&str]) = if cfg!(target_os = "linux") {
        ("ELF", &["PIE", "RELRO", "NX stack"])
    } else if cfg!(target_os = "macos") {
        ("Mach-O", &["PIE", "NX stack", "signed"])
    } else if cfg!(windows) {
        ("PE", &["ASLR", "NX", "CFG", "signed"])
    } else {
        ("ELF", &["PIE", "RELRO", "NX stack"])
    };
    assert!(out.lines().any(|l| l.trim() == kind), "{out}");
    for r in rows {
        assert!(
            out.lines().any(|l| l.trim_start().starts_with(r)),
            "{r}: {out}"
        );
    }
    let json: serde_json::Value =
        serde_json::from_str(ok(&s.cc(&["--json", "audit", &prog])).trim()).unwrap();
    assert_eq!(json["parts"][0]["kind"], kind);
    s.write("plain.txt", "not a program\n");
    assert_eq!(s.cc(&["audit", "plain.txt"]).status.code(), Some(3));
}

/// #37: `build --watch` builds, then builds again when the script is saved,
/// until it is stopped.
#[test]
fn watch_rebuilds_on_save() {
    let s = Sandbox::new();
    s.write("w.cig", "exhale \"one\"\n");
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    s.env(&mut c);
    let mut child = c
        .args(["build", "w.cig", "--watch"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("start the watch");
    let name = exe_name("w");
    // The program is run only when its file has changed: Windows will not
    // replace a program that is running, so a test that ran it in a loop
    // would hold the rebuild off.
    let last = std::cell::RefCell::new(None::<Vec<u8>>);
    let says = |want: &str| -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
        while std::time::Instant::now() < deadline {
            let now = fs::read(s.path().join(&name)).ok();
            if now.is_some() && now != *last.borrow() {
                *last.borrow_mut() = now;
                let o = s.prog(&name, &[]);
                if text(&o.stdout).trim() == want {
                    return true;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        false
    };
    let first = says("one");
    // A later time on a filesystem with coarse clocks, then the save.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    s.write("w.cig", "exhale \"two\"\n");
    let second = first && says("two");
    let _ = child.kill();
    let _ = child.wait();
    assert!(first, "the first build never ran");
    assert!(second, "the save was not rebuilt");
}

/// The files in a tar, by name: enough of ustar for an image's layout.
fn untar(t: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut at = 0;
    while at + 512 <= t.len() && t[at] != 0 {
        let h = &t[at..at + 512];
        let name = String::from_utf8_lossy(&h[..100])
            .trim_end_matches('\0')
            .to_string();
        let size = usize::from_str_radix(
            std::str::from_utf8(&h[124..135])
                .unwrap()
                .trim_matches(char::from(0)),
            8,
        )
        .unwrap();
        out.insert(name, t[at + 512..at + 512 + size].to_vec());
        at += 512 + size.div_ceil(512) * 512;
    }
    out
}

/// #41: `--emit oci` writes, beside a Linux program, an OCI image layout
/// whose one layer is the program itself: every digest names its blob, the
/// entrypoint is the program, and a rebuild writes the same bytes. Off
/// Linux it is refused, since the image is of a Linux program.
#[test]
fn emit_oci_writes_an_image_of_the_program() {
    use sha2::Digest;
    let s = Sandbox::new();
    s.write("hi.cig", "exhale \"hi\"\n");
    if !cfg!(target_os = "linux") {
        let r = s.cc(&["build", "hi.cig", "--emit", "oci"]);
        assert_eq!(r.status.code(), Some(3));
        assert!(
            text(&r.stderr).contains("an OCI image is of a Linux program"),
            "{}",
            text(&r.stderr)
        );
        return;
    }
    let out = ok(&s.cc(&["build", "hi.cig", "--emit", "oci"]));
    assert!(out.contains("hi.oci.tar"), "{out}");
    let image = fs::read(s.path().join("hi.oci.tar")).unwrap();
    let files = untar(&image);
    assert!(
        files.contains_key("oci-layout") && files.contains_key("index.json"),
        "{:?}",
        files.keys()
    );
    let blob =
        |d: &str| files[&format!("blobs/sha256/{}", d.trim_start_matches("sha256:"))].clone();
    let check = |d: &str| {
        let b = blob(d);
        assert_eq!(
            format!("sha256:{}", hex::encode(sha2::Sha256::digest(&b))),
            d
        );
        b
    };
    let index: serde_json::Value = serde_json::from_slice(&files["index.json"]).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&check(index["manifests"][0]["digest"].as_str().unwrap())).unwrap();
    let config: serde_json::Value =
        serde_json::from_slice(&check(manifest["config"]["digest"].as_str().unwrap())).unwrap();
    assert_eq!(config["os"], "linux");
    assert_eq!(config["config"]["Entrypoint"][0], "/hi");
    let layer = untar(&check(manifest["layers"][0]["digest"].as_str().unwrap()));
    assert_eq!(
        layer["hi"],
        fs::read(s.path().join("hi")).unwrap(),
        "the layer is the program"
    );
    // Docker's manifest names the same config and layer, and the tag.
    let docker: serde_json::Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    assert_eq!(docker[0]["RepoTags"][0], "localhost/hi:latest");
    for path in [
        docker[0]["Config"].as_str().unwrap(),
        docker[0]["Layers"][0].as_str().unwrap(),
    ] {
        assert!(files.contains_key(path), "{path} is not in the archive");
    }
    ok(&s.cc(&["build", "hi.cig", "--emit", "oci"]));
    assert_eq!(
        fs::read(s.path().join("hi.oci.tar")).unwrap(),
        image,
        "a rebuild wrote other bytes"
    );
}

/// #41: `--emit deb` writes, beside a Linux program, a `.deb` whose control
/// file names the package, version, architecture and maintainer and whose
/// `data.tar.gz` holds the program at `/usr/bin/<name>`. A rebuild writes
/// the same bytes. Off Linux it is refused, since the archive is of a Linux
/// program.
#[test]
fn emit_deb_writes_a_debian_package_of_the_program() {
    let s = Sandbox::new();
    s.write("hi.cig", "exhale \"hi\"\n");
    if !cfg!(target_os = "linux") {
        let r = s.cc(&["build", "hi.cig", "--emit", "deb"]);
        assert_eq!(r.status.code(), Some(3));
        assert!(
            text(&r.stderr).contains("a .deb is for a Linux target"),
            "{}",
            text(&r.stderr)
        );
        return;
    }
    let out = ok(&s.cc(&[
        "build",
        "hi.cig",
        "--emit",
        "deb",
        "--pkg-version",
        "1.2.3",
        "--pkg-maintainer",
        "Jay Taylor <jay@example.com>",
        "--pkg-description",
        "A hi program.",
    ]));
    // The machine's own architecture, as Debian names it: the program is
    // built for the host, so its package is too.
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "arm" => "armhf",
        "x86" => "i386",
        other => panic!("no Debian name for {other} in this test"),
    };
    let deb_name = format!("hi_1.2.3_{arch}.deb");
    assert!(out.contains(&deb_name), "{out}");
    let deb = fs::read(s.path().join(&deb_name)).unwrap();
    assert_eq!(&deb[..8], b"!<arch>\n", "the file is not an ar archive");
    // Three members in order: debian-binary, control.tar.gz, data.tar.gz.
    let members = ar_members(&deb[8..]);
    assert_eq!(
        members.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        vec!["debian-binary", "control.tar.gz", "data.tar.gz"],
    );
    assert_eq!(members[0].1, b"2.0\n");
    // `dpkg-deb --info` and `--contents` read the archive.
    let dpkg = std::process::Command::new("dpkg-deb")
        .args(["--info", s.path().join(&deb_name).to_str().unwrap()])
        .output();
    let dpkg = match dpkg {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("dpkg-deb --info: {e}"),
    };
    let info = text(&dpkg.stdout);
    assert!(dpkg.status.success(), "dpkg-deb --info failed: {info}");
    let arch_line = format!("Architecture: {arch}");
    for want in [
        "Package: hi",
        "Version: 1.2.3",
        arch_line.as_str(),
        "Maintainer: Jay Taylor <jay@example.com>",
        "Description: A hi program.",
    ] {
        assert!(info.contains(want), "{want:?} not in {info}");
    }
    let contents = std::process::Command::new("dpkg-deb")
        .args(["--contents", s.path().join(&deb_name).to_str().unwrap()])
        .output()
        .unwrap();
    let c = text(&contents.stdout);
    assert!(contents.status.success(), "dpkg-deb --contents: {c}");
    assert!(c.contains("./usr/bin/hi"), "{c}");
    // Time is zero and owner root, so the listing shows 0/0 and 1970.
    assert!(c.contains("0/0"), "{c}");
    assert!(c.contains("1970-"), "{c}");
    // A rebuild writes the same bytes.
    ok(&s.cc(&[
        "build",
        "hi.cig",
        "--emit",
        "deb",
        "--pkg-version",
        "1.2.3",
        "--pkg-maintainer",
        "Jay Taylor <jay@example.com>",
        "--pkg-description",
        "A hi program.",
    ]));
    assert_eq!(
        fs::read(s.path().join(&deb_name)).unwrap(),
        deb,
        "a rebuild wrote other bytes"
    );
}

/// The ar archive's members, by name: enough of BSD-style ar for a .deb's
/// three members (16-byte space-padded name, 60-byte header, data padded to
/// an even length with `\n`).
fn ar_members(mut b: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    while b.len() >= 60 {
        let name = std::str::from_utf8(&b[..16])
            .unwrap()
            .trim_end()
            .to_string();
        let size: usize = std::str::from_utf8(&b[48..58])
            .unwrap()
            .trim_end()
            .parse()
            .unwrap();
        b = &b[60..];
        out.push((name, b[..size].to_vec()));
        let step = size + size % 2;
        b = &b[step..];
    }
    out
}

/// #41: `cigcompile package --brew` writes a Homebrew formula pointing at
/// per-target release URLs with their sha256, and `--scoop` the same for
/// Windows. The output is stable: the same inputs write the same bytes.
#[test]
fn package_brew_and_scoop_name_each_release_assets_url_and_sha256() {
    let s = Sandbox::new();
    let sha_mac = "a".repeat(64);
    let sha_linux = "b".repeat(64);
    let sha_win = "c".repeat(64);
    let brew = ok(&s.cc(&[
        "package",
        "--brew",
        "--name",
        "tidy",
        "--version",
        "1.0.0",
        "--homepage",
        "https://example.com/tidy",
        "--license",
        "Apache-2.0",
        "--description",
        "Tidy downloads.",
        "--asset",
        &format!("aarch64-apple-darwin=https://example.com/tidy-1.0.0-macos-aarch64,{sha_mac}"),
        "--asset",
        &format!(
            "x86_64-unknown-linux-musl=https://example.com/tidy-1.0.0-linux-x86_64,{sha_linux}"
        ),
    ]));
    assert!(brew.starts_with("class Tidy < Formula\n"), "{brew}");
    assert!(brew.contains("desc \"Tidy downloads.\""));
    assert!(brew.contains("on_macos do"));
    assert!(brew.contains("on_linux do"));
    assert!(brew.contains(&format!("\"{sha_mac}\"")));
    assert!(brew.contains(&format!("\"{sha_linux}\"")));
    assert!(brew.contains("bin.install Dir[\"*\"].first => \"tidy\""));
    assert!(brew.contains("assert_predicate bin/\"tidy\", :exist?"));
    let scoop = ok(&s.cc(&[
        "package",
        "--scoop",
        "--name",
        "tidy",
        "--version",
        "1.0.0",
        "--homepage",
        "https://example.com/tidy",
        "--license",
        "Apache-2.0",
        "--description",
        "Tidy downloads.",
        "--asset",
        &format!(
            "x86_64-pc-windows-msvc=https://example.com/tidy-1.0.0-windows-x86_64.exe,{sha_win}"
        ),
    ]));
    let v: serde_json::Value = serde_json::from_str(&scoop).unwrap();
    assert_eq!(v["version"], "1.0.0");
    assert_eq!(v["license"], "Apache-2.0");
    assert_eq!(v["architecture"]["64bit"]["hash"], sha_win);
    assert_eq!(
        v["architecture"]["64bit"]["url"],
        "https://example.com/tidy-1.0.0-windows-x86_64.exe"
    );
    assert_eq!(v["bin"], "tidy.exe");
}

/// #41: `cigcompile package` reads the release from a JSON manifest, and
/// a `--asset` on the command line overrides one named in it. Golden: the
/// text is the same bytes on every run.
#[test]
fn package_reads_a_manifest_and_overrides_are_applied() {
    let s = Sandbox::new();
    let sha = "a".repeat(64);
    let sha_other = "9".repeat(64);
    let manifest = serde_json::json!({
        "name": "tidy",
        "version": "1.0.0",
        "homepage": "https://example.com/tidy",
        "license": "Apache-2.0",
        "description": "Tidy downloads.",
        "assets": [{
            "target": "aarch64-apple-darwin",
            "url": "https://example.com/tidy-1.0.0-macos-aarch64",
            "sha256": sha,
        }],
    });
    s.write("release.json", &manifest.to_string());
    let out1 = ok(&s.cc(&[
        "package",
        "--brew",
        "--manifest",
        "release.json",
        "--out",
        "tidy.rb",
    ]));
    assert!(out1.contains("wrote"), "{out1}");
    let a = fs::read_to_string(s.path().join("tidy.rb")).unwrap();
    assert!(a.contains("class Tidy < Formula"));
    assert!(a.contains(&format!("\"{sha}\"")));
    // A --asset on the command line replaces the manifest's for that target.
    let out2 = ok(&s.cc(&[
        "package",
        "--brew",
        "--manifest",
        "release.json",
        "--asset",
        &format!("aarch64-apple-darwin=https://example.com/other,{sha_other}"),
        "--out",
        "tidy2.rb",
    ]));
    assert!(out2.contains("wrote"), "{out2}");
    let b = fs::read_to_string(s.path().join("tidy2.rb")).unwrap();
    assert!(b.contains(&format!("\"{sha_other}\"")));
    assert!(!b.contains(&format!("\"{sha}\"")));
    assert!(b.contains("https://example.com/other"));
    // A rerun with the same inputs writes the same bytes.
    ok(&s.cc(&[
        "package",
        "--brew",
        "--manifest",
        "release.json",
        "--out",
        "tidy3.rb",
    ]));
    assert_eq!(
        fs::read_to_string(s.path().join("tidy3.rb")).unwrap(),
        a,
        "the formula was not reproducible"
    );
}

/// A release with no macOS or Linux asset cannot have a Homebrew formula;
/// one with no Windows asset cannot have a Scoop manifest. The command says
/// which.
#[test]
fn package_refuses_a_release_that_has_no_asset_for_the_tool() {
    let s = Sandbox::new();
    let sha = "a".repeat(64);
    let brew = s.cc(&[
        "package",
        "--brew",
        "--name",
        "tidy",
        "--version",
        "1.0.0",
        "--homepage",
        "https://example.com",
        "--license",
        "Apache-2.0",
        "--description",
        "A thing.",
        "--asset",
        &format!("x86_64-pc-windows-msvc=https://example.com/windows,{sha}"),
    ]);
    assert_eq!(brew.status.code(), Some(3));
    assert!(
        text(&brew.stderr).contains("macOS or Linux"),
        "{}",
        text(&brew.stderr)
    );
    let scoop = s.cc(&[
        "package",
        "--scoop",
        "--name",
        "tidy",
        "--version",
        "1.0.0",
        "--homepage",
        "https://example.com",
        "--license",
        "Apache-2.0",
        "--description",
        "A thing.",
        "--asset",
        &format!("aarch64-apple-darwin=https://example.com/macos,{sha}"),
    ]);
    assert_eq!(scoop.status.code(), Some(3));
    assert!(
        text(&scoop.stderr).contains("Windows"),
        "{}",
        text(&scoop.stderr)
    );
    // Without --brew or --scoop, it says to pick one.
    let neither = s.cc(&["package", "--name", "x"]);
    assert_eq!(neither.status.code(), Some(3));
    assert!(
        text(&neither.stderr).contains("--brew or --scoop"),
        "{}",
        text(&neither.stderr)
    );
    // A malformed --asset is refused with a clear message.
    let bad = s.cc(&[
        "package",
        "--brew",
        "--name",
        "x",
        "--version",
        "1.0.0",
        "--homepage",
        "https://example.com",
        "--license",
        "Apache-2.0",
        "--description",
        "x",
        "--asset",
        "aarch64-apple-darwin=https://example.com,short",
    ]);
    assert_eq!(bad.status.code(), Some(3));
    assert!(
        text(&bad.stderr).contains("64 hex"),
        "{}",
        text(&bad.stderr)
    );
}

/// #10: `build --sign <key>` writes a detached SSH signature beside each
/// program (and the SBOM, with --sbom too), with the namespace
/// `cigcompile-program`. `verify --signature <sig> --allowed-signers <f>`
/// checks it and reports `ok`, `DIFFERS` or `unchecked`. A flipped byte,
/// a wrong identity and another namespace all exit 1.
#[test]
fn build_sign_writes_a_detached_ssh_signature_and_verify_checks_it() {
    // ssh-keygen is on every Linux, macOS and Windows 10+ runner; skip
    // the test with a clear note where it is not.
    if !has_ssh_keygen() {
        eprintln!("ssh-keygen is not on this machine: skipping");
        return;
    }
    let s = Sandbox::new();
    s.write("hi.cig", "exhale \"hi\"\n");
    // Throwaway keys, never a real one.
    let key = s.path().join("k");
    ssh_keygen(&["-t", "ed25519", "-N", "", "-C", "signer@test", "-q", "-f"])
        .arg(&key)
        .status()
        .expect("make a test key");
    let pub_line = fs::read_to_string(s.path().join("k.pub")).unwrap();
    let pub_line = pub_line.trim();
    let allowed = s.path().join("allowed");
    fs::write(&allowed, format!("signer@test {pub_line}\n")).unwrap();

    // Build, signed. The SBOM is signed too.
    let out = ok(&s.cc(&["build", "hi.cig", "--sign", key.to_str().unwrap(), "--sbom"]));
    assert!(out.contains("cigcompile-program"), "{out}");
    let prog = s.exe("hi");
    let sig = s.path().join(format!("{}.sig", exe_name("hi")));
    let sbom_sig = s.path().join(format!("{}.cdx.json.sig", exe_name("hi")));
    assert!(sig.is_file(), "no {}", sig.display());
    assert!(sbom_sig.is_file(), "no {}", sbom_sig.display());
    let sig_text = fs::read_to_string(&sig).unwrap();
    assert!(
        sig_text.starts_with("-----BEGIN SSH SIGNATURE-----"),
        "{sig_text}"
    );

    let signature_arg = sig.to_str().unwrap();
    let allowed_arg = allowed.to_str().unwrap();

    // Table: signature ok, every other part ok.
    let good = ok(&s.cc(&[
        "verify",
        &exe_name("hi"),
        "--runtime",
        RT,
        "--script",
        "hi.cig",
        "--signature",
        signature_arg,
        "--allowed-signers",
        allowed_arg,
        "--identity",
        "signer@test",
    ]));
    assert!(
        good.lines()
            .any(|l| l.trim_start().starts_with("signature") && l.contains("ok")),
        "{good}"
    );

    // With no --identity, the allowed-signers file names the signer.
    let found = ok(&s.cc(&[
        "verify",
        &exe_name("hi"),
        "--runtime",
        RT,
        "--script",
        "hi.cig",
        "--signature",
        signature_arg,
        "--allowed-signers",
        allowed_arg,
    ]));
    assert!(
        found
            .lines()
            .any(|l| l.trim_start().starts_with("signature") && l.contains("ok")),
        "{found}"
    );
    // A file that does not list the key at all: DIFFERS, exit 1.
    let stranger = s.path().join("stranger");
    assert!(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&stranger)
        .status()
        .unwrap()
        .success());
    let stranger_pub = fs::read_to_string(stranger.with_extension("pub")).unwrap();
    let unlisted = s.path().join("unlisted");
    fs::write(&unlisted, format!("signer@test {}", stranger_pub.trim())).unwrap();
    let r = s.cc(&[
        "verify",
        &exe_name("hi"),
        "--runtime",
        RT,
        "--signature",
        signature_arg,
        "--allowed-signers",
        unlisted.to_str().unwrap(),
    ]);
    assert_eq!(r.status.code(), Some(1), "{}", text(&r.stdout));
    assert!(
        text(&r.stdout)
            .lines()
            .any(|l| l.contains("signature") && l.contains("DIFFERS")),
        "{}",
        text(&r.stdout)
    );

    // JSON names the signature part too.
    let json: serde_json::Value = serde_json::from_str(
        ok(&s.cc(&[
            "--json",
            "verify",
            &exe_name("hi"),
            "--runtime",
            RT,
            "--signature",
            signature_arg,
            "--allowed-signers",
            allowed_arg,
            "--identity",
            "signer@test",
        ]))
        .trim(),
    )
    .unwrap();
    assert_eq!(json["ok"], true, "{json}");
    assert!(
        json["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["part"] == "signature" && p["verdict"] == "ok"),
        "{json}"
    );

    // Without --allowed-signers, the signer is not checked and the verdict
    // is `unchecked` (but the signature's structure and namespace are
    // still held: so nothing about the program fails here).
    let unchecked = ok(&s.cc(&[
        "verify",
        &exe_name("hi"),
        "--runtime",
        RT,
        "--signature",
        signature_arg,
    ]));
    assert!(
        unchecked
            .lines()
            .any(|l| l.trim_start().starts_with("signature") && l.contains("unchecked")),
        "{unchecked}"
    );

    // Flip one byte in the program: the signature is of other bytes now,
    // so verify exits 1 and names the signature part DIFFERS.
    let tampered = s.path().join(exe_name("tampered"));
    {
        let mut bytes = fs::read(&prog).unwrap();
        let at = bytes.len() / 2;
        bytes[at] ^= 0xff;
        fs::write(&tampered, bytes).unwrap();
    }
    let tampered_sig = s.path().join(format!("{}.sig", exe_name("tampered")));
    fs::copy(&sig, &tampered_sig).unwrap();
    let r = s.cc(&[
        "verify",
        &exe_name("tampered"),
        "--runtime",
        RT,
        "--signature",
        tampered_sig.to_str().unwrap(),
        "--allowed-signers",
        allowed_arg,
        "--identity",
        "signer@test",
    ]);
    assert_eq!(r.status.code(), Some(1), "{}", text(&r.stdout));
    assert!(
        text(&r.stdout)
            .lines()
            .any(|l| l.contains("signature") && l.contains("DIFFERS")),
        "{}",
        text(&r.stdout)
    );

    // An allowed-signers file that names another identity does not let
    // this signer through.
    let other_allowed = s.path().join("other-allowed");
    fs::write(&other_allowed, format!("someone-else@test {pub_line}\n")).unwrap();
    let r = s.cc(&[
        "verify",
        &exe_name("hi"),
        "--runtime",
        RT,
        "--signature",
        signature_arg,
        "--allowed-signers",
        other_allowed.to_str().unwrap(),
        "--identity",
        "signer@test",
    ]);
    assert_eq!(r.status.code(), Some(1), "{}", text(&r.stdout));
    assert!(
        text(&r.stdout)
            .lines()
            .any(|l| l.contains("signature") && l.contains("DIFFERS")),
        "{}",
        text(&r.stdout)
    );

    // A signature made with another namespace is rejected here: cigcompile
    // signatures carry `cigcompile-program`, so one made as a git or
    // generic file signature cannot be replayed as a program signature.
    // ssh-keygen -Y sign writes `<file>.sig`; remove the one from the
    // build first so it does not prompt to overwrite.
    fs::remove_file(&sig).unwrap();
    let other_ns_sig = s.path().join(format!("{}.other.sig", exe_name("hi")));
    let status = ssh_keygen(&["-Y", "sign", "-f"])
        .arg(&key)
        .arg("-n")
        .arg("some-other-ns")
        .arg(&prog)
        .status()
        .expect("sign with another namespace");
    assert!(status.success());
    fs::rename(&sig, &other_ns_sig).unwrap();
    let r = s.cc(&[
        "verify",
        &exe_name("hi"),
        "--runtime",
        RT,
        "--signature",
        other_ns_sig.to_str().unwrap(),
        "--allowed-signers",
        allowed_arg,
        "--identity",
        "signer@test",
    ]);
    assert_eq!(r.status.code(), Some(1), "{}", text(&r.stdout));
    assert!(
        text(&r.stdout)
            .lines()
            .any(|l| l.contains("signature") && l.contains("DIFFERS")),
        "wrong-namespace: {}",
        text(&r.stdout)
    );
    // The namespace is enforced even by check-novalidate: no allowed-signers.
    let r = s.cc(&[
        "verify",
        &exe_name("hi"),
        "--runtime",
        RT,
        "--signature",
        other_ns_sig.to_str().unwrap(),
    ]);
    assert_eq!(r.status.code(), Some(1), "{}", text(&r.stdout));
    assert!(
        text(&r.stdout)
            .lines()
            .any(|l| l.contains("signature") && l.contains("DIFFERS")),
        "wrong-namespace check-novalidate: {}",
        text(&r.stdout)
    );
}

fn has_ssh_keygen() -> bool {
    Command::new("ssh-keygen")
        .arg("-?")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
}

fn ssh_keygen(args: &[&str]) -> Command {
    let mut c = Command::new("ssh-keygen");
    c.args(args);
    c
}

/// #38, item 1: `--emit cir-opt` is the explicit, after-the-passes name
/// for the verified IR. At stage A it reads as `--emit cir` does (both
/// are shaped by `-O`/`--passes`); the reserved name lets stage B split
/// them later without a flag change. The value `cir` keeps its current
/// output, byte for byte, because the existing tests depend on it.
#[test]
fn emit_cir_opt_is_the_explicit_after_passes_name_and_reads_as_cir() {
    let s = Sandbox::new();
    s.write("f.cig", "stick a = 2 + 3\nstick b = 7\nexhale a, b\n");
    let cir = ok(&s.cc(&["build", "f.cig", "--emit", "cir"]));
    let cir_opt = ok(&s.cc(&["build", "f.cig", "--emit", "cir-opt"]));
    assert_eq!(cir, cir_opt, "cir-opt reads as cir");
    assert!(
        cir.contains("const 5") && !cir.contains("bin +"),
        "after-passes IR: {cir}"
    );
    // `-O` and `--passes` apply to both names.
    let o0 = ok(&s.cc(&["build", "f.cig", "--emit", "cir-opt", "-O0"]));
    assert!(o0.contains("bin +") && !o0.contains("const 5"), "{o0}");
    // The parser refuses a name it does not know, and names the ones it does.
    let bad = s.cc(&["build", "f.cig", "--emit", "mips"]);
    assert_eq!(bad.status.code(), Some(3));
    let err = text(&bad.stderr);
    assert!(err.contains("cir") && err.contains("cir-opt"), "{err}");
}

/// #38, item 2: `--remarks` says what each pass did or left alone, with
/// `file:line:col` on every detail and a summary a pass; `--json` makes
/// each remark one JSON object a line on stderr. Works with `--emit
/// cir`/`cir-opt` and with a plain build, and leaves the IR unchanged.
#[test]
fn remarks_say_what_each_pass_did_or_left_alone() {
    let s = Sandbox::new();
    s.write("f.cig", "stick a = 2 + 3\nstick b = 7\nexhale a, b\n");
    // --emit cir --remarks: stderr carries the remarks, stdout the IR.
    let o = s.cc(&["build", "f.cig", "--emit", "cir", "--remarks"]);
    ok(&o);
    let err = text(&o.stderr);
    assert!(
        err.contains("fold-consts: folded 1 constant"),
        "a summary a pass: {err}"
    );
    assert!(
        err.contains("fold-consts: folded bin in @0 main to const 5"),
        "the folded op: {err}"
    );
    assert!(
        err.lines()
            .any(|l| l.starts_with("f.cig:1:11:") && l.contains("fold-consts:")),
        "every detail carries file:line:col: {err}"
    );
    assert!(
        err.contains("dead-pure: pruned 2 pure values"),
        "dead-pure summary: {err}"
    );
    let stdout = text(&o.stdout);
    assert!(stdout.contains("const 5"), "the IR is unchanged: {stdout}");
    // A pass that left the IR alone says so.
    s.write("calm.cig", "exhale args.get(0)\n");
    let o = s.cc(&["build", "calm.cig", "--emit", "cir", "--remarks"]);
    ok(&o);
    let err = text(&o.stderr);
    assert!(err.contains("fold-consts: nothing to fold"), "{err}");
    // --json writes one JSON object a line on stderr.
    let o = s.cc(&["--json", "build", "f.cig", "--emit", "cir", "--remarks"]);
    ok(&o);
    let lines: Vec<serde_json::Value> = text(&o.stderr)
        .lines()
        .map(|l| serde_json::from_str(l).expect("a remark line is JSON"))
        .collect();
    assert!(lines
        .iter()
        .any(|v| v["remark"] == "fold-consts" && v["message"] == "fold-consts: folded 1 constant"));
    assert!(lines
        .iter()
        .any(|v| v["remark"] == "fold-consts" && v["line"] == 1 && v["col"] == 11));
    // A plain build with --remarks says the same remarks and then builds.
    let out = ok(&s.cc(&["build", "f.cig", "--remarks"]));
    assert!(out.contains("compiled f.cig"), "{out}");
    assert!(s.exe("f").is_file());
    // Off: no remarks on stderr for the same script.
    let clean = s.cc(&["build", "f.cig", "--emit", "cir"]);
    ok(&clean);
    assert!(
        !text(&clean.stderr).contains("fold-consts:"),
        "stderr carries no remarks when the flag is off: {}",
        text(&clean.stderr)
    );
}

/// #38, item 3 (#30): `cigcompile bench <script>` runs one user script
/// through the same harness as the set, compiled against interpreted,
/// with the same statistics and output shape. The expected output is
/// what `cig run <script>` prints with no arguments: a sample that
/// drifts from it is `WRONG` and gets no time.
#[test]
fn bench_script_runs_one_user_script_through_the_set_harness() {
    let s = Sandbox::new();
    s.write("mine.cig", "exhale 1 + 2\n");
    let out = ok(&s.cc(&["bench", "mine.cig", "--runs", "2"]));
    // The table says the stage of the program it built, in its header and
    // in the row named after the script: a build with no flag, of a script
    // with nothing to compile.
    assert!(out.contains("compiled at stage b: up to"), "{out}");
    let row = out
        .lines()
        .find(|l| l.starts_with("mine "))
        .unwrap_or_else(|| panic!("no mine row:\n{out}"));
    assert!(
        row.split_whitespace().count() >= 4,
        "the row has the shape of a set row: {row}"
    );
    assert!(
        !row.contains("WRONG"),
        "the script is its own expected output: {row}"
    );
    // --json carries the one program and its interpreted/compiled times.
    let v: serde_json::Value =
        serde_json::from_str(ok(&s.cc(&["bench", "mine.cig", "--runs", "2", "--json"])).trim())
            .unwrap();
    let programs = v["programs"].as_array().unwrap();
    assert_eq!(programs.len(), 1, "one script -> one program: {v}");
    assert_eq!(programs[0]["name"], "mine");
    assert!(programs[0]["interpreted"]["median_ms"].is_number(), "{v}");
    assert!(programs[0]["compiled"]["median_ms"].is_number(), "{v}");
    // A script and --set together is a usage error (one or the other).
    let both = s.cc(&["bench", "mine.cig", "--set", "there", "--runs", "2"]);
    assert_eq!(both.status.code(), Some(3), "{}", text(&both.stderr));
}

/// #66: a `build --sign` whose sign step cannot go through writes
/// nothing to `--out`: no unsigned program, no SBOM, no image. A failing
/// signer refuses the build; a missing key refuses it the same.
#[test]
fn a_failed_sign_writes_nothing() {
    let s = Sandbox::new();
    s.write("fib.cig", "exhale 1\n");
    // --out is a clean folder: no leftover from a previous build.
    fs::create_dir_all(s.path().join("out")).unwrap();
    let out_path = s.path().join("out").join(exe_name("fib"));
    // A key that is not there: the pre-flight refuses with E1004 and
    // nothing in `out/` is touched.
    let nokey = s.path().join("nokey");
    let r = s.cc(&[
        "build",
        "fib.cig",
        "-o",
        out_path.to_str().unwrap(),
        "--sign",
        nokey.to_str().unwrap(),
        "--sbom",
    ]);
    assert_eq!(r.status.code(), Some(3), "{}", text(&r.stderr));
    assert!(text(&r.stderr).contains("E1004"), "{}", text(&r.stderr));
    // `out/` is empty: no program, no SBOM, no `.sig`.
    let left: Vec<_> = fs::read_dir(s.path().join("out"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(
        left.is_empty(),
        "a failed sign left files in --out: {left:?}"
    );
}

/// A build that does not sign, over a program that was signed, takes the
/// old signatures away when it replaces the program: a program and its
/// `.sig` always match. A rebuild that changes nothing keeps them.
#[test]
fn an_unsigned_rebuild_takes_the_old_signature_away() {
    if !has_ssh_keygen() {
        eprintln!("ssh-keygen is not on this machine: skipping");
        return;
    }
    let s = Sandbox::new();
    s.write("fib.cig", "exhale 1\n");
    s.write("fib2.cig", "exhale 2\n");
    let key = s.path().join("k");
    ssh_keygen(&["-t", "ed25519", "-N", "", "-C", "signer@test", "-q", "-f"])
        .arg(&key)
        .status()
        .expect("make a test key");
    let out_path = s.path().join("out").join(exe_name("fib"));
    let out = out_path.to_str().unwrap();
    ok(&s.cc(&[
        "build",
        "fib.cig",
        "-o",
        out,
        "--sign",
        key.to_str().unwrap(),
        "--sbom",
    ]));
    let sig = out_path.with_file_name(format!("{}.sig", exe_name("fib")));
    let sbom_sig = out_path.with_file_name(format!("{}.cdx.json.sig", exe_name("fib")));
    assert!(sig.is_file() && sbom_sig.is_file());
    // The same script, unsigned: nothing changed, so the signatures stay.
    ok(&s.cc(&["build", "fib.cig", "-o", out, "--sbom"]));
    assert!(sig.is_file(), "an unchanged program lost its signature");
    // Another script, unsigned: the program is replaced, its old
    // signatures go with the program they signed.
    let r = s.cc(&["build", "fib2.cig", "-o", out, "--sbom"]);
    ok(&r);
    assert!(
        !sig.exists(),
        "{} still sits beside a program it did not sign",
        sig.display()
    );
    assert!(
        !sbom_sig.exists(),
        "{} still sits beside an SBOM it did not sign",
        sbom_sig.display()
    );
    assert!(
        text(&r.stdout).contains("it signed the program from before"),
        "{}",
        text(&r.stdout)
    );
    // The same holds for a plain build, with nothing staged.
    ok(&s.cc(&[
        "build",
        "fib.cig",
        "-o",
        out,
        "--sign",
        key.to_str().unwrap(),
    ]));
    assert!(sig.is_file());
    ok(&s.cc(&["build", "fib2.cig", "-o", out]));
    assert!(!sig.exists(), "a plain rebuild left {}", sig.display());
}

/// #66: a `build --sign` that fails over an earlier signed program
/// leaves the earlier program and its `.sig` byte for byte. Without
/// this, a failed rebuild writes an unsigned program over the signed
/// one and takes the `.sig` with it.
#[test]
fn a_failed_sign_keeps_the_old_signed_program() {
    if !has_ssh_keygen() {
        eprintln!("ssh-keygen is not on this machine: skipping");
        return;
    }
    let s = Sandbox::new();
    s.write("fib.cig", "exhale 1\n");
    s.write("fib2.cig", "exhale 2\n");
    let key = s.path().join("k");
    ssh_keygen(&["-t", "ed25519", "-N", "", "-C", "signer@test", "-q", "-f"])
        .arg(&key)
        .status()
        .expect("make a test key");
    let out_path = s.path().join("out").join(exe_name("fib"));
    // First: a good signed build.
    ok(&s.cc(&[
        "build",
        "fib.cig",
        "-o",
        out_path.to_str().unwrap(),
        "--sign",
        key.to_str().unwrap(),
        "--sbom",
    ]));
    let sig = out_path.with_file_name(format!("{}.sig", exe_name("fib")));
    let sbom = out_path.with_file_name(format!("{}.cdx.json", exe_name("fib")));
    assert!(out_path.is_file(), "no {}", out_path.display());
    assert!(sig.is_file(), "no {}", sig.display());
    assert!(sbom.is_file(), "no {}", sbom.display());
    let program_before = fs::read(&out_path).unwrap();
    let sig_before = fs::read(&sig).unwrap();
    let sbom_before = fs::read(&sbom).unwrap();
    // Second: a build over the same --out with a failing signer. The
    // script differs so the new program would be different bytes.
    let nokey = s.path().join("nokey");
    let r = s.cc(&[
        "build",
        "fib2.cig",
        "-o",
        out_path.to_str().unwrap(),
        "--sign",
        nokey.to_str().unwrap(),
        "--sbom",
    ]);
    assert_eq!(r.status.code(), Some(3), "{}", text(&r.stderr));
    assert!(text(&r.stderr).contains("E1004"), "{}", text(&r.stderr));
    // The earlier program, SBOM and .sig are untouched, byte for byte.
    assert_eq!(fs::read(&out_path).unwrap(), program_before);
    assert_eq!(fs::read(&sig).unwrap(), sig_before);
    assert_eq!(fs::read(&sbom).unwrap(), sbom_before);
    // The staging folder is gone.
    let left: Vec<_> = fs::read_dir(out_path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains(".cigcompile-") && n.ends_with(".stage"))
        .collect();
    assert!(
        left.is_empty(),
        "a staging folder was left behind: {left:?}"
    );
}

/// #66: `build --sign` with `ssh-keygen` not on this machine refuses the
/// build up front (E1004) and writes nothing. The signer pre-flight runs
/// before the program is assembled or the SBOM written.
#[test]
fn no_ssh_keygen_refuses_before_building() {
    let s = Sandbox::new();
    s.write("fib.cig", "exhale 1\n");
    // Make a readable "key" file so the pre-flight does not stop on
    // the key being missing: it should stop on `ssh-keygen` missing
    // from PATH.
    let key = s.path().join("k");
    fs::write(&key, "unused for this test").unwrap();
    let out_path = s.path().join("out").join(exe_name("fib"));
    fs::create_dir_all(out_path.parent().unwrap()).unwrap();
    // Run with a PATH that has nothing on it: `ssh-keygen` is not
    // found, `Command::new` fails at spawn.
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    s.env(&mut c);
    c.env("PATH", s.path().join("no-tools-here"));
    let r = c
        .args([
            "build",
            "fib.cig",
            "-o",
            out_path.to_str().unwrap(),
            "--sign",
            key.to_str().unwrap(),
            "--sbom",
        ])
        .output()
        .expect("run cigcompile");
    assert_eq!(r.status.code(), Some(3), "{}", text(&r.stderr));
    assert!(text(&r.stderr).contains("E1004"), "{}", text(&r.stderr));
    assert!(
        text(&r.stderr).contains("ssh-keygen"),
        "the message names what is missing: {}",
        text(&r.stderr)
    );
    assert!(
        !out_path.exists(),
        "a program was written before the signer was checked"
    );
    let left: Vec<_> = fs::read_dir(out_path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(
        left.is_empty(),
        "files were written before the signer was checked: {left:?}"
    );
}

/// #66: a build that writes more than one output (program, `.sig`, SBOM,
/// image) has all of them or none of them in `--out`. A kill between
/// steps leaves the staging folder only; here a failing later step
/// stands in for the kill.
#[test]
fn outputs_appear_together() {
    if !has_ssh_keygen() {
        eprintln!("ssh-keygen is not on this machine: skipping");
        return;
    }
    if !cfg!(target_os = "linux") {
        // An OCI image is of a Linux program (`--emit oci` is refused
        // elsewhere), and this machine's runtime is the one at hand.
        eprintln!("--emit oci is Linux's: skipping");
        return;
    }
    let s = Sandbox::new();
    s.write("hi.cig", "exhale 1\n");
    let key = s.path().join("k");
    ssh_keygen(&["-t", "ed25519", "-N", "", "-C", "signer@test", "-q", "-f"])
        .arg(&key)
        .status()
        .expect("make a test key");
    let out_path = s.path().join("out").join(exe_name("hi"));
    // The good case: all four outputs land together.
    let args_oci = [
        "build",
        "hi.cig",
        "-o",
        out_path.to_str().unwrap(),
        "--sign",
        key.to_str().unwrap(),
        "--sbom",
        "--emit",
        "oci",
    ];
    ok(&s.cc(&args_oci));
    let sig = out_path.with_file_name(format!("{}.sig", exe_name("hi")));
    let sbom = out_path.with_file_name(format!("{}.cdx.json", exe_name("hi")));
    let image = out_path.with_file_name(format!("{}.oci.tar", exe_name("hi")));
    assert!(out_path.is_file(), "no {}", out_path.display());
    assert!(sig.is_file(), "no {}", sig.display());
    assert!(sbom.is_file(), "no {}", sbom.display());
    assert!(image.is_file(), "no {}", image.display());
    // The failing case: a fresh --out and a sign that cannot go through.
    // The build has to stop before the image is written, so no image
    // appears without the program, SBOM and signature beside it.
    let out2 = s.path().join("out2").join(exe_name("hi"));
    fs::create_dir_all(out2.parent().unwrap()).unwrap();
    let nokey = s.path().join("nokey");
    let args_fail = [
        "build",
        "hi.cig",
        "-o",
        out2.to_str().unwrap(),
        "--sign",
        nokey.to_str().unwrap(),
        "--sbom",
        "--emit",
        "oci",
    ];
    let r = s.cc(&args_fail);
    assert_eq!(r.status.code(), Some(3), "{}", text(&r.stderr));
    let left: Vec<_> = fs::read_dir(out2.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert!(
        left.is_empty(),
        "a failing build left some outputs but not others: {left:?}"
    );
}

/// #33: `--remarks` names every site a pass changed, as `file:line:col`,
/// byte for byte: tests/cir/remarks/sites.txt. After a deliberate change,
/// `CIR_UPDATE_GOLDEN=1` writes it again.
#[test]
fn remarks_name_their_sites() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cir/remarks");
    let lf = |t: String| t.replace("\r\n", "\n");
    let s = Sandbox::new();
    s.write(
        "sites.cig",
        &lf(std::fs::read_to_string(dir.join("sites.cig")).unwrap()),
    );
    let o = s.cc(&["build", "sites.cig", "--emit", "cir", "--remarks"]);
    ok(&o);
    let got = lf(text(&o.stderr));
    let golden = dir.join("sites.txt");
    if std::env::var_os("CIR_UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden, &got).unwrap();
    }
    assert_eq!(
        got,
        lf(std::fs::read_to_string(&golden).unwrap_or_default()),
        "CIR_UPDATE_GOLDEN=1 writes it again"
    );
}

/// #33 with #38: a pass with no remarks of its own (`copy-prop`, `sccp`)
/// is still said, as having changed the IR or not, so `--remarks` tells the
/// whole story of a fold that copy propagation made possible.
#[test]
fn remarks_say_a_pass_changed_the_ir_without_remarks_of_its_own() {
    let s = Sandbox::new();
    s.write(
        "c.cig",
        "stick a = 1\nstick b = a\nif b == 1 {\n  exhale \"one\"\n} else {\n  exhale \"other\"\n}\n",
    );
    let out = s.cc(&["build", "c.cig", "--emit", "cir", "--remarks"]);
    let err = text(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("copy-prop: changed the IR"), "{err}");
    assert!(err.contains("folded bin in @0 main to const true"), "{err}");
    assert!(err.contains("sccp: changed the IR"), "{err}");
    s.write("plain.cig", "exhale \"hi\"\n");
    let quiet = text(
        &s.cc(&["build", "plain.cig", "--emit", "cir", "--remarks"])
            .stderr,
    );
    assert!(quiet.contains("copy-prop: nothing to do"), "{quiet}");
}

/// `build --pass` writes a program pass from this machine's tin beside the
/// program; `verify --pass` holds it to that program, says who made it,
/// and trusts another machine's only through allowed signers. Checking
/// makes no key on a machine that has none, and a build without `--pass`
/// that replaces the program takes the old pass away (cig-script#186).
#[test]
fn a_program_pass_names_who_built_the_program() {
    let s = Sandbox::new();
    s.write("hi.cig", "exhale \"hi\"\n");
    let out = ok(&s.cc(&["build", "hi.cig", "--pass"]));
    let pass = s.path().join(format!("{}.pass", exe_name("hi")));
    assert!(out.contains("a program pass from this machine"), "{out}");
    assert!(
        fs::read_to_string(&pass).unwrap().starts_with("cigpass1."),
        "{}",
        pass.display()
    );
    let pass_arg = pass.to_str().unwrap().to_string();
    let good = ok(&s.cc(&[
        "verify",
        &exe_name("hi"),
        "--runtime",
        RT,
        "--pass",
        &pass_arg,
    ]));
    assert!(good.contains("made by this machine"), "{good}");

    // Another program: its sha256 is not the one the pass names.
    s.write("other.cig", "exhale \"other\"\n");
    ok(&s.cc(&["build", "other.cig"]));
    let o = s.cc(&[
        "verify",
        &exe_name("other"),
        "--runtime",
        RT,
        "--pass",
        &pass_arg,
    ]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stdout));
    assert!(
        text(&o.stdout).contains("another program"),
        "{}",
        text(&o.stdout)
    );

    // Another machine with no key of its own: not trusted until its
    // allowed signers name this machine for programs, and no key is made.
    let there = Sandbox::new();
    let prog = s.exe("hi");
    let prog_arg = prog.to_str().unwrap().to_string();
    let o = there.cc(&["verify", &prog_arg, "--runtime", RT, "--pass", &pass_arg]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stdout));
    assert!(
        text(&o.stdout).contains("cig pass key --kinds program"),
        "{}",
        text(&o.stdout)
    );
    let line = text(&s.cig(&["pass", "key", "--kinds", "program"]).stdout)
        .lines()
        .find(|l| l.contains("ssh-ed25519") && l.contains("cigpass-program"))
        .unwrap_or_else(|| panic!("no allowed-signers line"))
        .trim()
        .to_string();
    let allowed = there.path().join("allowed");
    fs::write(&allowed, format!("{line}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&allowed, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let trusted = ok(&there.cc(&[
        "verify",
        &prog_arg,
        "--runtime",
        RT,
        "--pass",
        &pass_arg,
        "--allowed-signers",
        allowed.to_str().unwrap(),
    ]));
    assert!(
        trusted
            .lines()
            .any(|l| l.trim_start().starts_with("pass ") && l.contains(" ok ")),
        "{trusted}"
    );
    assert!(
        !there.path().join(".cigscript-keys").exists(),
        "checking a pass made a key on the other machine"
    );

    // A build without --pass that replaces the program takes the pass away.
    s.write("hi.cig", "exhale \"hi again\"\n");
    let out = ok(&s.cc(&["build", "hi.cig"]));
    assert!(out.contains("it named the program from before"), "{out}");
    assert!(!pass.exists());
}

// ---- `cigcompile __doctor`, and the installer in the docs ----

impl Sandbox {
    /// `cigcompile __doctor --json` with `tweak` applied to the command.
    fn doctor_with(&self, args: &[&str], tweak: impl FnOnce(&mut Command)) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
        self.env(&mut c);
        tweak(&mut c);
        c.arg("__doctor").args(args).output().expect("run __doctor")
    }
}

fn findings_of(o: &Output) -> serde_json::Value {
    let v: serde_json::Value =
        serde_json::from_slice(&o.stdout).expect("__doctor --json prints one JSON document");
    v
}

fn finding<'a>(doc: &'a serde_json::Value, check: &str) -> &'a serde_json::Value {
    doc["findings"]
        .as_array()
        .expect("findings is a list")
        .iter()
        .find(|f| f["check"] == check)
        .unwrap_or_else(|| panic!("no finding for {check}: {doc}"))
}

#[test]
fn doctor_json_has_the_installer_finding_shape() {
    let sb = Sandbox::new();
    let o = sb.doctor_with(&["--json"], |_| {});
    assert_eq!(o.status.code(), Some(0));
    let doc = findings_of(&o);
    assert_eq!(doc["tool"], "cigcompile");
    assert_eq!(doc["version"], env!("CARGO_PKG_VERSION"));
    let list = doc["findings"].as_array().expect("a list");
    assert!(!list.is_empty());
    for f in list {
        let keys: Vec<&str> = f.as_object().unwrap().keys().map(String::as_str).collect();
        for k in ["check", "severity", "found", "because", "fix"] {
            assert!(keys.contains(&k), "{f} lacks {k}");
        }
        assert_eq!(keys.len(), 5, "{f}");
        assert!(f["check"].is_string() && f["found"].is_string() && f["because"].is_string());
        assert!(
            matches!(f["severity"].as_str(), Some("ok" | "note" | "action")),
            "{f}"
        );
        assert!(f["fix"].is_null() || f["fix"].is_string(), "{f}");
    }
    for check in [
        "runtime",
        "runtime-pin",
        "cache",
        "humidor",
        "fetched-runtimes",
        "openssh",
    ] {
        finding(&doc, check);
    }
}

#[test]
fn doctor_finds_the_runtime_it_would_use_and_agrees_with_the_pin() {
    let sb = Sandbox::new();
    let doc = findings_of(&sb.doctor_with(&["--json"], |_| {}));
    let rt = finding(&doc, "runtime");
    assert_eq!(rt["severity"], "ok", "{rt}");
    assert!(rt["found"].as_str().unwrap().contains("CIGCOMPILE_RUNTIME"));
    let pin = finding(&doc, "runtime-pin");
    assert_eq!(pin["severity"], "ok", "{pin}");
    let version = sb.cc(&["--version"]);
    let version = String::from_utf8_lossy(&version.stdout);
    let says = version.trim().split("makes programs for ").nth(1).unwrap();
    let cig = says.trim_end_matches(')');
    assert!(pin["found"].as_str().unwrap().contains(cig), "{pin}");
}

#[test]
fn doctor_says_when_the_runtime_is_not_usable_and_still_exits_zero() {
    let sb = Sandbox::new();
    let missing = sb.path().join("no-such-cig");
    let o = sb.doctor_with(&["--json"], |c| {
        c.env("CIGCOMPILE_RUNTIME", &missing);
    });
    assert_eq!(o.status.code(), Some(0));
    let doc = findings_of(&o);
    let rt = finding(&doc, "runtime");
    assert_eq!(rt["severity"], "action", "{rt}");
    assert!(rt["fix"].as_str().unwrap().contains("--runtime"), "{rt}");
    assert_eq!(finding(&doc, "runtime-pin")["severity"], "note");
}

#[test]
fn doctor_counts_what_is_kept_with_sizes() {
    let sb = Sandbox::new();
    let home = sb.path().join("home");
    let fetched = home
        .join("cigcompile")
        .join("runtimes")
        .join("0.0.1")
        .join("linux-x86_64");
    fs::create_dir_all(&fetched).unwrap();
    fs::write(fetched.join("cig"), vec![0u8; 2048]).unwrap();
    fs::create_dir_all(home.join("cache").join("compile")).unwrap();
    fs::write(
        home.join("cache").join("compile").join("index.json"),
        br#"{"format":1,"runtimes":{},"programs":{}}"#,
    )
    .unwrap();
    let doc = findings_of(&sb.doctor_with(&["--json"], |_| {}));
    let f = finding(&doc, "fetched-runtimes");
    assert_eq!(f["severity"], "note", "{f}");
    assert!(f["found"].as_str().unwrap().contains("2.0 KiB"), "{f}");
    assert!(f["found"].as_str().unwrap().contains("0.0.1"), "{f}");
    assert_eq!(finding(&doc, "cache")["severity"], "ok");
    assert!(finding(&doc, "cache")["found"]
        .as_str()
        .unwrap()
        .contains("B"));
    // A damaged build index is a note: it is only a shortcut.
    fs::write(home.join("cache").join("compile").join("index.json"), b"{").unwrap();
    let doc = findings_of(&sb.doctor_with(&["--json"], |_| {}));
    assert_eq!(finding(&doc, "cache")["severity"], "note");
}

#[test]
fn doctor_notes_a_missing_openssh_only_as_a_note() {
    let sb = Sandbox::new();
    let empty = sb.path().join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    let doc = findings_of(&sb.doctor_with(&["--json"], |c| {
        c.env("PATH", &empty);
    }));
    let f = finding(&doc, "openssh");
    assert_eq!(f["severity"], "note", "{f}");
    assert!(f["found"].as_str().unwrap().contains("ssh-keygen"), "{f}");
}

#[test]
fn doctor_writes_nothing() {
    let sb = Sandbox::new();
    let before: Vec<_> = fs::read_dir(sb.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    let o = sb.doctor_with(&["--json"], |_| {});
    assert_eq!(o.status.code(), Some(0));
    let after: Vec<_> = fs::read_dir(sb.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(
        before, after,
        "the home and the build index are not created"
    );
    assert!(!sb.path().join("home").exists());
}

#[cfg(unix)]
#[test]
fn doctor_never_calls_the_installer() {
    use std::os::unix::fs::PermissionsExt;
    let sb = Sandbox::new();
    let bin = sb.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let marker = sb.path().join("installer-was-called");
    let fake = bin.join("ciginstaller");
    fs::write(
        &fake,
        format!("#!/bin/sh\ntouch '{}'\nexit 9\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .unwrap();
    let o = sb.doctor_with(&["--json"], |c| {
        c.env("PATH", &path)
            .env("CIGSCRIPT_HOME", sb.path().join("home"));
    });
    assert_eq!(o.status.code(), Some(0));
    assert!(!marker.exists(), "__doctor called ciginstaller");
}

#[test]
fn doctor_text_exits_zero_and_is_hidden_from_help() {
    let sb = Sandbox::new();
    let o = sb.doctor_with(&[], |_| {});
    assert_eq!(o.status.code(), Some(0));
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(text.contains("runtime:"), "{text}");
    let help = String::from_utf8_lossy(&sb.cc(&["--help"]).stdout).to_string();
    assert!(!help.contains("__doctor"), "{help}");
}

/// A file of the repository, read as the docs a reader sees.
fn repo_text(rel: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn the_docs_install_through_ciginstaller_and_teach_no_manual_recipe() {
    for rel in ["README.md", "docs/getting-started.md"] {
        let t = repo_text(rel);
        for gone in [
            "gh attestation verify",
            "sha256sum -c",
            "shasum -a 256 -c",
            "install -m 755",
            "curl -LO",
            "curl -fsSLO",
            "base=https://github.com",
        ] {
            assert!(!t.contains(gone), "{rel} still teaches `{gone}`");
        }
        assert!(t.contains("ciginstaller install pack builder"), "{rel}");
        assert!(t.contains("ciginstaller install carton"), "{rel}");
        assert!(
            t.contains("https://github.com/otmof-ops/cig-installer#install"),
            "{rel}"
        );
    }
}

#[test]
fn the_docs_name_the_installers_update_uninstall_and_bug_commands() {
    let support = repo_text("SUPPORT.md");
    assert!(support.contains("ciginstaller update"));
    assert!(support.contains("ciginstaller uninstall cigcompile"));
    assert!(support.contains("ciginstaller bug cigcompile"));
    assert!(support.contains("cigcompile reduce"));
    for rel in ["docs/README.md", "docs/troubleshooting.md"] {
        assert!(repo_text(rel).contains("ciginstaller"), "{rel}");
    }
    assert!(repo_text("docs/README.md").contains("ciginstaller uninstall cigcompile"));
    let bug = repo_text(".github/ISSUE_TEMPLATE/bug-report.yml");
    assert!(bug.contains("ciginstaller bug cigcompile"));
    assert!(bug.contains("cigcompile reduce"));
    assert!(bug.contains("ciginstaller status"));
}

#[test]
fn cigcompile_has_no_update_or_uninstall_commands() {
    let sb = Sandbox::new();
    for sub in ["update", "uninstall", "doctor"] {
        let o = sb.cc(&[sub]);
        assert_eq!(o.status.code(), Some(3), "{sub} is not a command");
    }
}

/// A fake `ciginstaller` in `bin` that records its arguments and exits `code`.
#[cfg(unix)]
fn fake_installer(sb: &Sandbox, code: i32) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let bin = sb.path().join("fakebin");
    fs::create_dir_all(&bin).unwrap();
    let log = sb.path().join("installer-args");
    let fake = bin.join("ciginstaller");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > '{}'\necho from-the-installer\nexit {code}\n",
            log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

#[cfg(unix)]
#[test]
fn report_hands_over_to_ciginstaller_bug_and_passes_the_exit_code_through() {
    let sb = Sandbox::new();
    let (bin, log) = fake_installer(&sb, 7);
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    sb.env(&mut c);
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .unwrap();
    let o = c
        .env("PATH", path)
        .args(["report", "--last", "--help", "x y"])
        .output()
        .expect("run cigcompile");
    assert_eq!(o.status.code(), Some(7));
    assert!(text(&o.stdout).contains("from-the-installer"));
    assert_eq!(
        fs::read_to_string(log).unwrap(),
        "bug\ncigcompile\n--last\n--help\nx y\n"
    );
}

#[test]
fn report_without_ciginstaller_says_whose_job_it_is_and_exits_127() {
    let sb = Sandbox::new();
    let mut c = Command::new(env!("CARGO_BIN_EXE_cigcompile"));
    sb.env(&mut c);
    let o = c
        .env("PATH", "")
        .env("HOME", sb.path().join("nohome"))
        .args(["report"])
        .output()
        .expect("run cigcompile");
    assert_eq!(o.status.code(), Some(127));
    let err = text(&o.stderr);
    let mut lines = err.lines();
    assert_eq!(
        lines.next(),
        Some("cigcompile report is ciginstaller's job now: ciginstaller bug cigcompile")
    );
    assert_eq!(
        lines.next(),
        Some("get ciginstaller: https://github.com/otmof-ops/cig-installer#install")
    );
}

#[test]
fn the_docs_name_cigcompile_report_beside_the_installers_bug() {
    for rel in [
        "SUPPORT.md",
        "docs/commands.md",
        ".github/ISSUE_TEMPLATE/bug-report.yml",
    ] {
        let t = repo_text(rel);
        assert!(t.contains("cigcompile report"), "{rel}");
        assert!(t.contains("ciginstaller bug cigcompile"), "{rel}");
    }
}

/// A saved `bench --json` result of one benchmark: `n` samples about `ms`,
/// as the gates read them.
fn saved_result(name: &str, ms: f64, jitter: f64) -> String {
    let samples: Vec<f64> = (0..10)
        .map(|i| ms * (1.0 + jitter * ((i as f64) / 9.0 - 0.5)))
        .collect();
    let mut sorted = samples.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mean = samples.iter().sum::<f64>() / 10.0;
    let var = samples.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / 10.0;
    serde_json::json!({"programs": [{
        "name": name,
        "interpreted": {"median_ms": sorted[5], "cv": var.sqrt() / mean,
                        "samples_ms": samples, "rss_bytes": 10_000_000},
    }]})
    .to_string()
}

/// The regression gate (#30): a saved baseline against a saved result, on
/// the command line. A planted 10% slowdown fails the run, a result within
/// noise passes, and a noisy benchmark is said and never gated.
#[test]
fn the_regression_gate_trips_from_the_command_line() {
    let s = Sandbox::new();
    s.write("main.json", &saved_result("x", 100.0, 0.02));
    s.write("slow.json", &saved_result("x", 110.0, 0.02));
    s.write("same.json", &saved_result("x", 100.5, 0.02));
    s.write("noisy-main.json", &saved_result("x", 100.0, 0.6));
    s.write("noisy-slow.json", &saved_result("x", 125.0, 0.6));
    let o = s.cc(&["bench", "--against", "main.json", "--current", "slow.json"]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}{}", text(&o.stderr));
    assert!(
        out.contains("SLOWER") && out.contains("x (interpreted)"),
        "{out}"
    );
    let o = s.cc(&["bench", "--against", "main.json", "--current", "same.json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
    let o = s.cc(&[
        "bench",
        "--against",
        "noisy-main.json",
        "--current",
        "noisy-slow.json",
        "--markdown",
    ]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out}");
    assert!(out.contains("noisy, not gated"), "{out}");
    assert!(out.contains("| benchmark | main ms |"), "{out}");
    // Rounds pool: two files for a side are one side.
    let o = s.cc(&[
        "bench",
        "--against",
        "main.json",
        "--against",
        "same.json",
        "--current",
        "slow.json",
        "--current",
        "slow.json",
    ]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stdout));
    // A file that is not a bench result is a usage error, not a pass.
    s.write("junk.json", "{}");
    let o = s.cc(&["bench", "--against", "junk.json", "--current", "main.json"]);
    assert_eq!(o.status.code(), Some(3), "{}", text(&o.stderr));
}

/// The nightly trend gate (#30): five slower nights in a row fail.
#[test]
fn the_nightly_trend_fails_after_five_slower_nights() {
    let s = Sandbox::new();
    for (i, ms) in [100.0, 101.0, 102.5, 104.0, 105.5, 107.0]
        .iter()
        .enumerate()
    {
        s.write(
            &format!("history/2026-11-0{}.json", i + 1),
            &saved_result("x", *ms, 0.01),
        );
    }
    let o = s.cc(&["bench", "--trend", "history"]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(out.contains("5 night(s) in a row"), "{out}");
    s.write("history/2026-11-07.json", &saved_result("x", 100.0, 0.01));
    let o = s.cc(&["bench", "--trend", "history"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
}

/// `--only` runs part of the set; a name that is not in it is a usage error.
#[test]
fn bench_only_runs_the_named_benchmarks() {
    let s = Sandbox::new();
    s.write("set/a.cig", "exhale 1\n");
    s.write("set/a.expect", "1\n");
    s.write("set/b.cig", "exhale 2\n");
    s.write("set/b.expect", "2\n");
    let out = ok(&s.cc(&["bench", "--set", "set", "--runs", "2", "--only", "b"]));
    assert!(out.lines().any(|l| l.starts_with("b ")), "{out}");
    assert!(!out.lines().any(|l| l.starts_with("a ")), "{out}");
    let o = s.cc(&["bench", "--set", "set", "--only", "nope"]);
    assert_eq!(o.status.code(), Some(3), "{}", text(&o.stderr));
}

/// `--alloc` with a runtime that does not count says nothing for the
/// column: a dash, and a null in the JSON, never a zero. And it fails: a column
/// that nobody filled looks like one that was looked at. One that is not there
/// is a usage error.
#[test]
fn a_runtime_that_does_not_count_gives_no_allocation_numbers_and_fails() {
    let s = Sandbox::new();
    s.write("set/one.cig", "exhale 1\n");
    s.write("set/one.expect", "1\n");
    // The programs run in folders of their own: the path is the one from here.
    std::fs::copy(RT, s.path().join("counts")).unwrap();
    let bench = |rt: &str| {
        s.cc(&[
            "bench", "--set", "set", "--runs", "2", "--alloc", rt, "--json",
        ])
    };
    let o = bench("counts");
    let v: serde_json::Value = serde_json::from_str(text(&o.stdout).trim()).unwrap();
    let counting = cfg!(feature = "alloc-count");
    assert_eq!(o.status.code(), Some(if counting { 0 } else { 1 }));
    let said = text(&o.stderr).contains("no benchmark left a count");
    assert_eq!(said, !counting, "{}", text(&o.stderr));
    for allocs in [
        &v["programs"][0]["allocs"],
        &v["programs"][0]["compiled"]["allocs"],
    ] {
        assert_eq!(allocs.is_object(), counting, "{v}");
        if counting {
            let n = |what: &str| allocs[what].as_u64().unwrap();
            assert!(
                n("count") > 0 && n("most") > 0 && n("bytes") >= n("most"),
                "{v}"
            );
        }
    }
    let o = bench("nowhere");
    assert_eq!(o.status.code(), Some(3), "{}", text(&o.stderr));
    assert!(
        text(&o.stderr).contains("--alloc nowhere"),
        "{}",
        text(&o.stderr)
    );
}

/// The references are said with their versions, or as not installed, and
/// never as a row of invented numbers (#30).
#[test]
fn the_references_are_said_with_their_versions() {
    let s = Sandbox::new();
    s.write("set/one.cig", "exhale 1\n");
    s.write("set/one.expect", "1\n");
    let v: serde_json::Value = serde_json::from_str(
        ok(&s.cc(&["bench", "--set", "set", "--runs", "2", "--ref", "--json"])).trim(),
    )
    .unwrap();
    for lang in ["Python", "Node", "Rust"] {
        assert!(v["references"][lang].is_string(), "{lang}: {v}");
    }
    // `one` has no reference source, so no reference time exists for it.
    assert!(v["programs"][0]["refs"]["py"]["median_ms"].is_null(), "{v}");
}

/// Python, Node and Rust print what the `.expect` files say (#30). Needs
/// those tools, so it is the nightly's (`cargo test --release --test cli --
/// --ignored references_agree`): a tool that is not installed is said, and
/// its column is empty; a reference that prints something else is WRONG and
/// fails here.
#[test]
#[ignore = "needs python3, node and rustc: the nightly runs it"]
fn references_agree_with_the_expect_files() {
    let s = Sandbox::new();
    let o = s.cc(&["bench", "--ref", "--runs", "1", "--json"]);
    let v: serde_json::Value = serde_json::from_str(text(&o.stdout).trim())
        .unwrap_or_else(|e| panic!("{e}\n{}\n{}", text(&o.stdout), text(&o.stderr)));
    let mut checked = 0;
    for p in v["programs"].as_array().unwrap() {
        for (lang, side) in p["refs"].as_object().unwrap() {
            assert!(
                side.get("wrong").is_none(),
                "{} ({lang}): {}",
                p["name"],
                side["wrong"]
            );
            checked += usize::from(side.get("median_ms").is_some());
        }
    }
    let have_any = v["references"]
        .as_object()
        .unwrap()
        .values()
        .any(|x| x != "not installed");
    assert!(
        !have_any || checked > 0,
        "tools installed, no reference ran"
    );
}

/// cig-compile#8 and #31: cigo's `orchestrate.cig`, of the checkout
/// `CIGO_SRC` names, with its pack taking its own flags, built at stage a
/// and at stage b: `--version`, `help` and `list` in a project say what
/// `cig run orchestrate.cig --` says (the interpreter's check warnings
/// aside: a program said them when it was built). Without `CIGO_SRC` it
/// says so and passes.
#[test]
fn cigos_program_at_stage_b_says_what_cig_run_says() {
    let Some(src) = std::env::var_os("CIGO_SRC").map(PathBuf::from) else {
        eprintln!("note: skipping; set CIGO_SRC to a cig-orchestrator checkout");
        return;
    };
    let s = Sandbox::new();
    let script = fs::read_to_string(src.join("orchestrate.cig")).expect("orchestrate.cig");
    let script = script.replacen("pack { \".\" }", "pack { \".\", own_flags: true }", 1);
    assert!(script.contains("own_flags: true"), "cigo's pack moved");
    s.write("orchestrate.cig", &script);
    for stage in ["a", "b"] {
        ok(&s.cc(&[
            "build",
            "orchestrate.cig",
            "--stage",
            stage,
            "-o",
            &exe_name(&format!("cigo-{stage}")),
        ]));
        let r = record_of(&s.exe(&format!("cigo-{stage}")));
        assert_eq!(r.stage.as_str(), stage);
        assert!(r.own_flags);
    }
    s.write(
        "proj/cig-tasks.json",
        "{\n  \"project\": \"demo\",\n  \"tasks\": {\n    \"lint\": {\"cmd\": [\"python3\", \"lint.py\"], \"desc\": \"style\"},\n    \"build\": {\"cmd\": [\"sh\", \"build.sh\"], \"needs\": [\"lint\"]}\n  }\n}\n",
    );
    let without_warnings = |e: &str| {
        let mut lines: Vec<&str> = e.split('\n').collect();
        while lines.first().is_some_and(|l| l.starts_with("warning[")) {
            let end = lines
                .iter()
                .position(|l| l.is_empty())
                .unwrap_or(lines.len() - 1);
            lines.drain(..=end);
        }
        lines.join("\n")
    };
    let in_proj = |c: &mut Command| {
        s.env(c);
        c.current_dir(s.path().join("proj"))
            .env("CIGO_HOME", s.path().join("cigo-home"))
            .env("HOME", s.path().join("h"));
    };
    for args in [&["--version"][..], &["help"], &["list"]] {
        let mut c = Command::new(RT);
        in_proj(&mut c);
        let want = c
            .args(["run", "../orchestrate.cig", "--"])
            .args(args)
            .output()
            .unwrap();
        for stage in ["a", "b"] {
            let mut c = Command::new(s.exe(&format!("cigo-{stage}")));
            in_proj(&mut c);
            let got = c.args(args).output().unwrap();
            assert_eq!(
                got.status.code(),
                want.status.code(),
                "{args:?} stage {stage}"
            );
            assert_eq!(
                text(&got.stdout),
                text(&want.stdout),
                "{args:?} stage {stage}"
            );
            assert_eq!(
                without_warnings(&text(&got.stderr)),
                without_warnings(&text(&want.stderr)),
                "{args:?} stage {stage}"
            );
        }
    }
}
