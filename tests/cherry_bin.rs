// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `cig-cherry` as it is built: a bytecode module on standard input and a
//! stage c section of its bodies on standard output (`bodies`); a script's
//! text on standard input and the section a stage c program carries for it
//! on standard output (`entries`); the versions answer `cig cherry
//! warm` reads before it sends either; and a profile after the module or
//! the text (`--profile <N>`): how it is cut from standard input, what is
//! refused of it, and that it changes the code of the sites it gives a
//! guess and nothing else.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use cig_native::profile::{self, Profile, Seen};
use cig_native::tagset::{Lists, TagSet};
use cig_native::{Arch, Rule, Section, Tables};
use cigscript::cig_bytecode as bc;
use wait_timeout::ChildExt;

const CHERRY: &str = env!("CARGO_BIN_EXE_cig-cherry");

/// Where `cigcompile build --stage c` makes native code (`native_arch`
/// in `src/build.rs`).
const NATIVE: bool = cfg!(any(
    all(
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_arch = "x86_64", windows)
));

/// A loop at the top level and a loop in a function: two bodies under
/// the plan.
const LOOPS: &str = "pull sum(n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 7\n  }\n  snuff t\n}\nroll total = 0\nfor i in 0..1000 {\n  total += i\n}\nexhale total + sum(1000)\n";

/// Nothing the plan picks: no loop, no function.
const HELLO: &str = "exhale \"hello\"\n";

/// A loop at the top level, and a function that makes a string: the
/// plan leaves the function to the bytecode, `every` gives it a body.
const PLAIN: &str = "pull label(n) { snuff \"total = ${n}\" }\nroll t = 0\nfor i in 0..1000 {\n  t += i\n}\nexhale label(t)\n";

/// What one run of `cig-cherry` came to.
struct Ran {
    code: Option<i32>,
    out: Vec<u8>,
    err: String,
}

/// Run `c` with `input` on its standard input, each pipe on a thread of
/// its own, for at most two minutes.
fn run(mut c: Command, input: &[u8]) -> Ran {
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start cig-cherry");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let input = input.to_vec();
    // A run that ends before it reads closes the pipe: not this side's
    // failure.
    let feed = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let out = std::thread::spawn(move || {
        let mut b = Vec::new();
        stdout.read_to_end(&mut b).expect("read standard output");
        b
    });
    let err = std::thread::spawn(move || {
        let mut b = Vec::new();
        stderr.read_to_end(&mut b).expect("read standard error");
        b
    });
    let status = match child.wait_timeout(Duration::from_secs(120)).expect("wait") {
        Some(s) => s,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            panic!("cig-cherry did not finish in 120 seconds");
        }
    };
    feed.join().unwrap();
    Ran {
        code: status.code(),
        out: out.join().unwrap(),
        err: String::from_utf8(err.join().unwrap()).expect("standard error is UTF-8"),
    }
}

fn command(args: &[&str]) -> Command {
    let mut c = Command::new(CHERRY);
    c.args(args).env_remove("CIGCOMPILE_BODIES");
    c
}

fn cherry(args: &[&str], input: &[u8]) -> Ran {
    run(command(args), input)
}

/// The answer of a run that was accepted: status 0 and a silent
/// standard error.
fn answer(r: &Ran) -> &[u8] {
    assert_eq!(r.code, Some(0), "standard error:\n{}", r.err);
    assert_eq!(
        r.err, "",
        "a run that is not asked for a report says nothing"
    );
    &r.out
}

/// A refusal: `code`, nothing on standard output, one line on standard
/// error that holds `says`.
fn refused(r: &Ran, code: i32, says: &str, case: &str) {
    assert_eq!(r.code, Some(code), "{case}: standard error:\n{}", r.err);
    assert!(
        r.out.is_empty(),
        "{case}: {} bytes on standard output",
        r.out.len()
    );
    assert!(
        r.err.starts_with("cig-cherry: ") && r.err.ends_with('\n') && r.err.lines().count() == 1,
        "{case}: one line, not {:?}",
        r.err
    );
    assert!(
        r.err.contains(says),
        "{case}: {:?} does not say {says:?}",
        r.err
    );
}

/// A script as `cig run` lowers it: the verified module's bytes.
fn module_of(source: &str) -> Vec<u8> {
    let program = cigscript::syntax::parse(source).expect("the script parses");
    assert!(
        cigscript::check::check(&program, &[]).errors.is_empty(),
        "the script checks"
    );
    cigscript::lower::module_bytes(&program, "script.cig").expect("the script lowers")
}

/// The machine these tests ask for by default: this one, where the
/// section has a code for it.
fn host() -> Arch {
    Arch::host().unwrap_or(Arch::X86_64)
}

fn name(arch: Arch) -> &'static str {
    match arch {
        Arch::X86_64 => "x86-64",
        Arch::Aarch64 => "aarch64",
    }
}

fn other(arch: Arch) -> Arch {
    match arch {
        Arch::X86_64 => Arch::Aarch64,
        Arch::Aarch64 => Arch::X86_64,
    }
}

fn bodies(module: &[u8], arch: Arch, more: &[&str]) -> Ran {
    let mut args = vec!["bodies", "--arch", name(arch)];
    args.extend_from_slice(more);
    cherry(&args, module)
}

/// What the library gives for `module`, a section that holds bodies and
/// nothing else: `None` when no function gets one.
fn joined(module: &[u8], rule: Rule, arch: Arch) -> Option<Vec<u8>> {
    let parsed = bc::parse_module(module).expect("a module");
    let verified = bc::verify_module(&parsed).expect("it verifies");
    let hash = bc::module_hash(module).unwrap();
    let made = cig_codegen::body_section(&verified, hash, rule, arch).expect("the generator");
    (!made.bytes.is_empty()).then_some(made.bytes)
}

/// How many functions a module holds, the top level among them.
fn functions(f: &bc::Function) -> usize {
    1 + f.children.iter().map(functions).sum::<usize>()
}

/// Each body of a section: its function, its resume points and its
/// code, from its offset to the next offset the section's tables name
/// (the section records no length).
fn body_codes(s: &Section) -> Vec<(u32, Vec<u32>, Vec<u8>)> {
    let mut starts: Vec<u32> = s
        .entries
        .iter()
        .map(|e| e.offset)
        .chain(s.bodies.iter().map(|b| b.offset))
        .collect();
    starts.push(u32::try_from(s.code.len()).unwrap());
    starts.sort_unstable();
    s.bodies
        .iter()
        .map(|b| {
            let end = *starts.iter().find(|at| **at > b.offset).expect("an end");
            (
                b.func,
                b.resumes.clone(),
                s.code[b.offset as usize..end as usize].to_vec(),
            )
        })
        .collect()
}

/// The bytes of a body, of what a line of the report says after `body`: more
/// of it, the calls it has in place say, is behind a semicolon.
fn body_bytes(said: &str) -> u32 {
    let (bytes, _) = said.split_once("; ").unwrap_or((said, ""));
    bytes.parse().unwrap_or_else(|_| panic!("{said:?}"))
}

/// The sha256 of the file at `path`, in hex.
fn hash_of(path: &str) -> String {
    let bytes = std::fs::read(path).expect("reads");
    blake3::hash(&bytes).to_hex().to_string()
}

/// `cig cherry warm` knows a compiler by its file and by this answer, and a
/// launcher's file never changes. Two builds of the compiler that say the
/// same of themselves otherwise answer with another last line.
#[cfg(unix)]
#[test]
fn versions_name_the_executable_behind_a_launcher() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("a folder");
    let at = |name: &str| dir.path().join(name);
    let built = std::fs::read(env!("CARGO_BIN_EXE_cig-cherry")).expect("reads");
    // The same program with a byte more at its end: another file, and every
    // constant the same.
    let mut other = built.clone();
    other.push(0);
    // It starts the one that the file beside it names.
    let here = dir.path().display();
    let launcher = format!("#!/bin/sh\nexec \"{here}/$(cat '{here}/which')\" \"$@\"\n");
    for (name, bytes) in [
        ("one", built.as_slice()),
        ("two", other.as_slice()),
        ("cig-cherry", launcher.as_bytes()),
    ] {
        std::fs::write(at(name), bytes).expect("writes");
        std::fs::set_permissions(at(name), std::fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let ask = |behind: &str| {
        std::fs::write(at("which"), behind).expect("writes");
        let mut asked = Command::new(at("cig-cherry"));
        asked.arg("--versions");
        // A program another test of this process starts holds a copy of every
        // open file until it is that program, and one of them can be a file
        // that was just written here: it is busy for that moment.
        let busy = |out: &std::io::Result<std::process::Output>| match out {
            Ok(out) => String::from_utf8_lossy(&out.stderr).contains("Text file busy"),
            Err(e) => e.kind() == std::io::ErrorKind::ExecutableFileBusy,
        };
        let mut out = asked.output();
        for _ in 0..500 {
            if !busy(&out) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            out = asked.output();
        }
        let out = out.expect("runs");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).expect("text")
    };
    let (one, two) = (ask("one"), ask("two"));
    let split = |s: &str| {
        let (before, image) = s.trim_end().rsplit_once("\nimage ").expect("its last line");
        (before.to_string(), image.to_string())
    };
    let ((before, first), (after, second)) = (split(&one), split(&two));
    assert_eq!(before, after, "all but the image is the same");
    assert_ne!(first, second);
    assert_eq!(first, hash_of(env!("CARGO_BIN_EXE_cig-cherry")));
}

/// A package's version as `Cargo.lock` records it.
fn locked(package: &str) -> String {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).unwrap();
    let lock: toml::Value = toml::from_str(&lock).expect("Cargo.lock is TOML");
    let versions: Vec<&str> = lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["name"].as_str() == Some(package))
        .map(|p| p["version"].as_str().unwrap())
        .collect();
    assert_eq!(
        versions.len(),
        1,
        "one `{package}` in the lock: {versions:?}"
    );
    versions[0].to_string()
}

/// The versions answer: twelve names, once each, in the order the
/// interface gives, each with the constant this test was built with, a
/// `backend` line for each back end that makes code for this machine, and
/// last the BLAKE3 of the executable that answered.
#[test]
fn versions_are_this_builds_constants() {
    let r = cherry(&["--versions"], b"");
    let said = String::from_utf8(answer(&r).to_vec()).expect("text");
    let this = format!(
        "cigcompile-{}+cig-codegen-{}",
        env!("CARGO_PKG_VERSION"),
        locked("cig-codegen")
    );
    let cranelift = format!("{this}+cranelift-{}", locked("cranelift-codegen"));
    let flint = format!("{this}+flint");
    // An entry's header holds a generator of up to 64 bytes, with no space.
    for name in [&cranelift, &flint] {
        assert!(!name.contains(char::is_whitespace), "{name:?}");
        assert!(name.len() <= cig_native::cache::GENERATOR_LEN, "{name:?}");
    }
    // Both make code for every machine there is a code for, and Flint is taken
    // where none is named.
    let made_by = [
        ("backend", format!("cranelift {cranelift}")),
        ("backend", format!("flint {flint}")),
    ];
    let taken = flint;
    let want = [
        ("cig-cherry", env!("CARGO_PKG_VERSION").to_string()),
        ("cigscript", cigscript::VERSION.to_string()),
        ("lowering", cigscript::lower::VERSION.to_string()),
        ("level", cigscript::lower::DEFAULT_LEVEL.to_string()),
        ("bytecode", bc::FORMAT_VERSION.to_string()),
        ("section", cig_native::VERSION.to_string()),
        ("interface", cig_native::INTERFACE.to_string()),
        ("profile", profile::FORMAT.to_string()),
        ("generator", taken),
        ("arch", "x86-64 aarch64".to_string()),
        ("auto", "1".to_string()),
        ("running", "1".to_string()),
        ("try", "1".to_string()),
        ("threads", "1".to_string()),
    ];
    let exe = env!("CARGO_BIN_EXE_cig-cherry");
    let image = ("image", hash_of(exe));
    let want = want.into_iter().chain(made_by).chain([image]);
    let want: String = want.map(|(n, v)| format!("{n} {v}\n")).collect();
    assert_eq!(said, want);
    // Whoever says which file they started, by its mark, is told that it's this one. Another
    // file's mark is a launcher's, and the answer is the same as with none.
    let mark = |file: &str| {
        let mark = cigscript::burn::nativecache::Mark::of(std::path::Path::new(file));
        mark.expect("a file").written()
    };
    let told = cherry(&["--versions", "--file", &mark(exe)], b"");
    let started = want.replace(&format!("image {}\n", hash_of(exe)), "image started\n");
    assert_eq!(String::from_utf8_lossy(answer(&told)), started);
    let told = cherry(&["--versions", "--file", &mark(file!())], b"");
    assert_eq!(String::from_utf8_lossy(answer(&told)), want);
    // Every machine it names is one `bodies` takes, and this machine is
    // among them where a section has a code for it.
    let arch = said.lines().find_map(|l| l.strip_prefix("arch ")).unwrap();
    let module = module_of(HELLO);
    for word in arch.split(' ') {
        let r = cherry(&["bodies", "--arch", word], &module);
        assert_eq!(answer(&r), b"", "--arch {word}");
    }
    if let Some(this) = Arch::host() {
        assert!(arch.split(' ').any(|w| w == name(this)), "{arch}");
    }
    // Nothing follows `--versions`.
    refused(
        &cherry(&["--versions", "bodies"], b""),
        2,
        "--versions",
        "--versions and more",
    );
}

/// A module's bodies come back as a section the runtime reads: for this
/// module, with no entry and no site, the bodies in function order.
#[test]
fn a_modules_bodies_come_back_as_a_section_the_runtime_reads() {
    let module = module_of(LOOPS);
    let r = bodies(&module, host(), &[]);
    let bytes = answer(&r);
    let s = Section::parse(bytes).expect("a section");
    let t = Tables::parse(bytes).expect("its tables, as a runtime reads them");
    assert_eq!(s.arch, host());
    assert_eq!(Some(s.module), bc::module_hash(&module));
    assert_eq!((s.entries.len(), s.sites.len()), (0, 0));
    assert_eq!(s.rule, Rule::Loops);
    assert_eq!((t.bodies.as_slice(), t.rule), (s.bodies.as_slice(), s.rule));
    assert_eq!(t.code_len as usize, s.code.len());
    assert!(
        s.bodies.len() >= 2,
        "the top level's loop and `sum`'s: {:?}",
        s.bodies
    );
    for pair in s.bodies.windows(2) {
        assert!(pair[0].func < pair[1].func, "by function: {:?}", s.bodies);
        assert!(pair[0].offset < pair[1].offset, "by offset: {:?}", s.bodies);
    }
    let count = functions(&bc::parse_module(&module).unwrap().main);
    for b in &s.bodies {
        assert!((b.func as usize) < count, "function {} of {count}", b.func);
        assert!((b.offset as usize) < s.code.len());
        assert_eq!(b.offset % host().code_align(), 0);
        assert!(!b.resumes.is_empty());
        assert!(b.resumes.windows(2).all(|p| p[0] < p[1]), "{:?}", b.resumes);
    }
}

/// The answer is the library's, and the same every time: wherever it is
/// run from and whatever its environment holds.
#[test]
fn the_same_module_gives_the_same_bytes_and_they_are_the_librarys() {
    let module = module_of(LOOPS);
    let first = bodies(&module, host(), &[]);
    let first = answer(&first);
    // The library's function, and the steps it is made of.
    let parsed = bc::parse_module(&module).unwrap();
    let verified = bc::verify_module(&parsed).expect("the module verifies");
    let hash = bc::module_hash(&module).unwrap();
    let made =
        cig_codegen::body_section(&verified, hash, Rule::Loops, host()).expect("the generator");
    assert_eq!(first, made.bytes.as_slice(), "the library's function");
    assert_eq!(made.report.len(), functions(&parsed.main));
    assert_eq!(Some(first), joined(&module, Rule::Loops, host()).as_deref());
    // Again.
    let second = bodies(&module, host(), &[]);
    assert_eq!(first, answer(&second));
    // From another folder, with nothing in its environment.
    let elsewhere = tempfile::tempdir().unwrap();
    let mut c = command(&["bodies", "--arch", name(host())]);
    c.env_clear().current_dir(elsewhere.path());
    if let Some(root) = std::env::var_os("SystemRoot") {
        c.env("SystemRoot", root);
    }
    assert_eq!(first, answer(&run(c, &module)));
}

/// Nothing to compile answers with nothing: not an empty section.
#[test]
fn a_module_with_no_planned_loop_gives_nothing() {
    let module = module_of(HELLO);
    let r = bodies(&module, host(), &[]);
    assert_eq!(answer(&r), b"");
    assert_eq!(joined(&module, Rule::Loops, host()), None);
    let parsed = bc::parse_module(&module).unwrap();
    let verified = bc::verify_module(&parsed).unwrap();
    let hash = bc::module_hash(&module).unwrap();
    let made = cig_codegen::body_section(&verified, hash, Rule::Loops, host()).unwrap();
    assert!(made.bytes.is_empty(), "the library gives no bytes either");
    assert_eq!(made.report.len(), 1, "and still says why");
}

/// What is not a module is refused with status 3, in the parser's own
/// words.
#[test]
fn what_is_not_a_module_is_refused() {
    let module = module_of(LOOPS);
    let noise: Vec<u8> = (0u32..100).map(|i| (i * 37 + 11) as u8).collect();
    let mut changed = module.clone();
    *changed.last_mut().unwrap() ^= 0x01;
    let mut newer = module.clone();
    newer[4..6].copy_from_slice(&(bc::FORMAT_VERSION + 1).to_le_bytes());
    let cases: [(&str, &[u8], &str); 5] = [
        ("100 bytes of noise", &noise, "magic"),
        (
            "a module cut in half",
            &module[..module.len() / 2],
            "hash does not match",
        ),
        ("a module cut inside its header", &module[..20], "truncated"),
        (
            "a module with one byte changed",
            &changed,
            "hash does not match",
        ),
        ("another format version", &newer, "version"),
    ];
    for (case, input, says) in cases {
        let why = bc::parse_module(input).expect_err(case).to_string();
        assert!(why.contains(says), "{case}: the parser says {why:?}");
        for rule in ["loops", "every"] {
            refused(&bodies(input, host(), &["--rule", rule]), 3, &why, case);
        }
    }
    refused(&bodies(b"", host(), &[]), 3, "empty", "no input");
}

/// A module that parses and does not verify is refused with status 3
/// before the generator sees it: one made from nothing, and a lowered
/// one changed and hashed again.
#[test]
fn a_module_that_does_not_verify_is_refused_before_the_generator() {
    let far = bc::Instr::asbx(bc::Op::JMP, 0, 1000);
    let mut made = bc::Module::empty("made.cig");
    made.main.instrs.insert(0, far);
    let mut lowered = bc::parse_module(&module_of(LOOPS)).unwrap();
    lowered.main.instrs[0] = far;
    for (case, module) in [
        ("made from nothing", made),
        ("lowered and changed", lowered),
    ] {
        let bytes = bc::serialize_module(&module);
        let parsed = bc::parse_module(&bytes).expect("it parses: its hash is right");
        assert_eq!(parsed, module, "{case}");
        let why = bc::verify_module(&parsed).expect_err(case).to_string();
        for rule in ["loops", "every"] {
            let r = bodies(&bytes, host(), &["--rule", rule]);
            refused(&r, 3, &why, case);
            assert!(r.err.contains("verify"), "{case}: {:?}", r.err);
        }
    }
}

/// A command line that is not the interface's is status 2, whatever is
/// on standard input; `--help` says what the executable is.
#[test]
fn usage_is_status_two() {
    let module = module_of(LOOPS);
    let host = name(host());
    let cases: [(&[&str], &str); 10] = [
        (&[], "command"),
        (&["frobnicate"], "frobnicate"),
        (&["bodies"], "--arch"),
        (&["bodies", "--arch"], "--arch"),
        (&["bodies", "--arch", "mips"], "mips"),
        (
            &["bodies", "--arch", host, "--rule", "sometimes"],
            "sometimes",
        ),
        (&["bodies", "--arch", host, "--rule"], "--rule"),
        (&["bodies", "--arch", host, "--arch", host], "--arch"),
        (&["bodies", "--arch", host, "--quiet"], "--quiet"),
        (&["bodies", "--arch", host, "module.cigb"], "module.cigb"),
    ];
    for (args, says) in cases {
        refused(&cherry(args, &module), 2, says, &format!("{args:?}"));
    }
    for flag in ["--help", "-h"] {
        let r = cherry(&[flag], b"");
        let said = String::from_utf8(answer(&r).to_vec()).unwrap();
        assert!(said.contains("`cig cherry warm` starts it"), "{said}");
        assert!(
            said.contains("cig-cherry bodies --arch <x86-64|aarch64>"),
            "{said}"
        );
        assert!(said.contains("cig-cherry --versions"), "{said}");
    }
}

/// `--rule every` gives every function a body where the plan leaves
/// one to the bytecode, and the footer says which rule it was.
#[test]
fn rule_every_gives_more_bodies_than_loops() {
    let module = module_of(PLAIN);
    let loops = bodies(&module, host(), &["--rule", "loops"]);
    let default = bodies(&module, host(), &[]);
    assert_eq!(answer(&loops), answer(&default), "loops is the default");
    let every = bodies(&module, host(), &["--rule", "every"]);
    let (loops, every) = (
        Section::parse(answer(&loops)).unwrap(),
        Section::parse(answer(&every)).unwrap(),
    );
    assert_eq!((loops.rule, every.rule), (Rule::Loops, Rule::Every));
    assert!(
        every.bodies.len() > loops.bodies.len(),
        "{} under every, {} under loops",
        every.bodies.len(),
        loops.bodies.len()
    );
    assert_eq!(
        Some(every.to_bytes().unwrap()),
        joined(&module, Rule::Every, host())
    );
}

/// `CIGCOMPILE_BODIES` is `cigcompile build`'s switch: here it changes
/// nothing, under either rule.
#[test]
fn cigcompile_bodies_changes_nothing() {
    let module = module_of(PLAIN);
    for rule in ["loops", "every"] {
        let args = ["bodies", "--arch", name(host()), "--rule", rule, "--report"];
        let plain = cherry(&args, &module);
        assert_eq!(plain.code, Some(0), "{}", plain.err);
        assert!(!plain.out.is_empty());
        for value in ["none", "loops", "every", "every-frame", "every-checked", ""] {
            let mut c = command(&args);
            c.env("CIGCOMPILE_BODIES", value);
            let r = run(c, &module);
            assert_eq!(r.code, Some(0), "CIGCOMPILE_BODIES={value}: {}", r.err);
            assert_eq!(r.out, plain.out, "CIGCOMPILE_BODIES={value} --rule {rule}");
            assert_eq!(r.err, plain.err, "CIGCOMPILE_BODIES={value} --rule {rule}");
        }
    }
}

/// `--report` adds a line a function and a line of totals to standard
/// error, and changes no byte of standard output.
#[test]
fn report_adds_lines_to_standard_error_and_changes_no_byte_of_standard_output() {
    for (source, rule) in [
        (LOOPS, "loops"),
        (PLAIN, "loops"),
        (PLAIN, "every"),
        (HELLO, "loops"),
    ] {
        let module = module_of(source);
        let quiet = bodies(&module, host(), &["--rule", rule]);
        let said = bodies(&module, host(), &["--rule", rule, "--report"]);
        assert_eq!(answer(&quiet), said.out.as_slice());
        assert_eq!(said.code, Some(0));
        let section = match said.out.is_empty() {
            true => None,
            false => Some(Section::parse(&said.out).unwrap()),
        };
        let with_body: Vec<u32> = section
            .iter()
            .flat_map(|s| &s.bodies)
            .map(|b| b.func)
            .collect();
        let count = functions(&bc::parse_module(&module).unwrap().main);
        let lines: Vec<&str> = said.err.lines().collect();
        assert_eq!(
            lines.len(),
            count + 1,
            "a line a function and the totals:\n{}",
            said.err
        );
        let mut reported = Vec::new();
        for (i, line) in lines[..count].iter().enumerate() {
            let rest = line
                .strip_prefix(&format!("fn{i} "))
                .unwrap_or_else(|| panic!("{line:?}"));
            match rest.strip_prefix("body ") {
                Some(said) => {
                    assert!(body_bytes(said) > 0, "{line:?}");
                    reported.push(i as u32);
                }
                None => {
                    let why = rest
                        .strip_prefix("none: ")
                        .unwrap_or_else(|| panic!("{line:?}"));
                    assert!(!why.is_empty(), "{line:?}");
                }
            }
        }
        assert_eq!(
            reported, with_body,
            "the functions it says have a body are the section's"
        );
        assert_eq!(
            lines[count],
            format!(
                "total bodies {} functions {count} bytes {}",
                with_body.len(),
                section.as_ref().map_or(0, |s| s.code.len())
            )
        );
    }
}

/// The other architecture: a section for the machine that was asked
/// for, whatever machine this is.
#[test]
fn the_other_architecture_is_compiled_for_on_this_one() {
    let module = module_of(LOOPS);
    let there = other(host());
    let r = bodies(&module, there, &[]);
    let s = Section::parse(answer(&r)).expect("a section");
    assert_eq!(s.arch, there);
    assert_eq!(Some(s.module), bc::module_hash(&module));
    assert!(s.bodies.len() >= 2);
    assert_eq!(
        Some(answer(&r)),
        joined(&module, Rule::Loops, there).as_deref()
    );
    let here = bodies(&module, host(), &[]);
    assert_ne!(answer(&r), answer(&here));
}

/// The module and the native section of the program `cigcompile build
/// --stage c` makes of `source`.
fn built(script: &str, source: &str) -> (Vec<u8>, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(at.join(format!("{script}.cig")), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cigcompile"))
        .current_dir(at)
        .env("CIGSCRIPT_HOME", at.join("home"))
        .env("NO_COLOR", "1")
        .env("CIG_SEAL_KEY", "file")
        .env("CIG_ENGINE", "tree")
        .env("CIG_DOCTOR", "0")
        .env("CIG_REPORTS", "never")
        .env("CIG_INTERNAL_TRACKER_DIR", at.join("tracker"))
        .env("CIG_UPDATE_MANIFEST", at.join("no-releases.json"))
        .env("CIGCOMPILE_RUNTIME", env!("CARGO_BIN_EXE_cig-runtime"))
        .env("CIGCOMPILE_OFFLINE", "1")
        .env_remove("CI")
        .env_remove("CIGCOMPILE_BODIES")
        .args(["build", &format!("{script}.cig"), "--stage", "c"])
        .output()
        .expect("run cigcompile");
    assert!(
        out.status.success(),
        "{script}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let program = format!("{script}{}", std::env::consts::EXE_SUFFIX);
    let mut f = std::fs::File::open(at.join(program)).unwrap();
    let program = cigscript::program::read(&mut f)
        .expect("the program reads")
        .expect("a program");
    assert_eq!(program.stage(), cigscript::program::Stage::C, "{script}");
    (
        program.bytecode(&mut f).expect("its module"),
        program.body(&mut f, "native").expect("its native code"),
    )
}

/// `ours` is what a run of the script gets and `theirs` what a compiled program has. The same
/// functions have a body. A run may go without its native code for a moment and come back in the
/// middle of any loop (otmof-ops/cig-script, decision 0012), so its bodies have a way in at each
/// loop's head, and a program's have those that it takes. Where the two have the same ways in
/// they are the same, byte for byte: that many are given back.
fn a_programs_bodies_are_a_runs(script: &str, ours: &Section, theirs: &Section) -> usize {
    let mut same = 0;
    let (ours, theirs) = (body_codes(ours), body_codes(theirs));
    let funcs = |all: &[(u32, Vec<u32>, Vec<u8>)]| all.iter().map(|b| b.0).collect::<Vec<_>>();
    assert_eq!(funcs(&ours), funcs(&theirs), "{script}");
    for (our, their) in ours.iter().zip(&theirs) {
        let (func, ways) = (our.0, &our.1);
        assert!(
            their.1.iter().all(|pc| ways.contains(pc)),
            "{script}, fn{func}: a program's ways in {:?}, a run's {ways:?}",
            their.1
        );
        if *ways == their.1 {
            assert!(our.2 == their.2, "{script}, fn{func}: other bytes");
            same += 1;
        }
    }
    same
}

/// The bodies are the compiled program's bodies: for five scripts, each
/// body in the answer is that function's body in the section `cigcompile
/// build --stage c` makes of the same module ([`a_programs_bodies_are_a_runs`]).
#[test]
fn bodies_of_a_module_are_the_stage_c_bodies_byte_for_byte() {
    if !NATIVE {
        println!("skipped: `cigcompile build --stage c` makes no native code for this machine");
        return;
    }
    let scripts = [
        ("loop", include_str!("../bench/loop.cig")),
        ("mandel", include_str!("../bench/mandel.cig")),
        ("fannkuch", include_str!("../bench/fannkuch.cig")),
        ("nbody", include_str!("../bench/nbody.cig")),
        ("lists", include_str!("../bench/lists.cig")),
    ];
    let mut same = 0;
    for (script, source) in scripts {
        let (module, native) = built(script, source);
        let theirs = Section::parse(&native).expect("the program's section");
        assert_eq!(Some(theirs.module), bc::module_hash(&module), "{script}");
        assert_eq!(theirs.rule, Rule::Loops, "{script}");
        assert!(!theirs.bodies.is_empty(), "{script}: a program with a body");
        let r = bodies(&module, host(), &[]);
        let ours = Section::parse(answer(&r)).expect("a section");
        assert_eq!(ours.module, theirs.module, "{script}");
        same += a_programs_bodies_are_a_runs(script, &ours, &theirs);
        assert_eq!(
            Some(answer(&r)),
            joined(&module, Rule::Loops, host()).as_deref(),
            "{script}"
        );
    }
    assert!(same >= 2, "{same} bodies are the same");
}

/// Whether strace is there, and a word where it isn't.
#[cfg(target_os = "linux")]
fn has_strace() -> bool {
    let version = Command::new("strace")
        .arg("-V")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let there = version.is_ok_and(|s| s.success());
    if !there {
        println!("skipped: strace is not installed");
    }
    there
}

/// The paths a run of `cig-cherry` opens or tries to, in order, with
/// what the run came to; `None` where strace cannot trace.
#[cfg(target_os = "linux")]
fn opened(args: &[&str], input: &[u8]) -> Option<(Ran, Vec<String>)> {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("trace");
    let mut c = Command::new("strace");
    c.args(["-f", "-e", "trace=?open,openat,?openat2,?creat", "-o"])
        .arg(&trace)
        .arg(CHERRY)
        .args(args)
        .env_remove("CIGCOMPILE_BODIES");
    let ran = run(c, input);
    let log = std::fs::read_to_string(&trace).unwrap_or_default();
    if log.is_empty() || (ran.code != Some(0) && ran.err.to_ascii_lowercase().contains("ptrace")) {
        println!("skipped: strace cannot trace here: {}", ran.err.trim());
        return None;
    }
    let paths = log
        .lines()
        .filter(|l| l.contains("open") || l.contains("creat"))
        .filter_map(|l| l.split('"').nth(1))
        .map(str::to_string)
        .collect();
    Some((ran, paths))
}

/// The paths a run opens by starting, in order: what a run that only
/// prints the versions opens, less the one file that answer reads, this
/// executable's own, once, for its `image` line. `None` where strace
/// cannot trace.
#[cfg(target_os = "linux")]
fn opened_by_starting() -> Option<Vec<String>> {
    let (versions, mut paths) = opened(&["--versions"], b"")?;
    assert_eq!(versions.code, Some(0), "{}", versions.err);
    let own = |path: &String| path == "/proc/self/exe";
    assert_eq!(paths.iter().filter(|p| own(p)).count(), 1, "{paths:#?}");
    paths.retain(|p| !own(p));
    Some(paths)
}

/// It opens no file of its own. Every path a `bodies` run opens is one
/// the process opens before any of this executable's code runs: the
/// loader's (its cache and the shared libraries), and, in a build
/// against glibc, the standard library's one reading of
/// `/proc/self/maps` for the main thread's stack. A run that only
/// prints the versions opens the same paths, in the same order, and its
/// own executable besides ([`opened_by_starting`]).
#[cfg(target_os = "linux")]
#[test]
fn it_opens_no_file_of_its_own() {
    if !has_strace() {
        return;
    }
    let module = module_of(LOOPS);
    let args = ["bodies", "--arch", name(host()), "--report"];
    let plain = cherry(&args, &module);
    assert_eq!(plain.code, Some(0), "{}", plain.err);
    assert!(!plain.out.is_empty());
    let Some((traced, paths)) = opened(&args, &module) else {
        return;
    };
    // The traced run is the run: the same answer and the same report.
    assert_eq!(
        (traced.code, &traced.out, &traced.err),
        (Some(0), &plain.out, &plain.err)
    );
    let before_main = |path: &str| {
        let file = path.rsplit('/').next().unwrap_or(path);
        path == "/etc/ld.so.cache"
            || file.ends_with(".so")
            || file.contains(".so.")
            || path == "/proc/self/maps"
    };
    let own: Vec<&String> = paths.iter().filter(|p| !before_main(p)).collect();
    assert!(own.is_empty(), "paths of its own: {own:?}\nof {paths:#?}");
    assert!(
        paths.iter().filter(|p| *p == "/proc/self/maps").count() <= 1,
        "{paths:#?}"
    );
    let Some(starting) = opened_by_starting() else {
        return;
    };
    assert_eq!(paths, starting, "compiling opens what starting opens");
}

/// However many functions are made at a time, the answer and the report are the same bytes, and
/// no file is opened for it.
#[cfg(unix)]
#[test]
fn the_answer_is_the_same_with_any_number_of_threads() {
    let module = module_of(&long_script());
    let args = [
        "bodies",
        "--arch",
        name(host()),
        "--report",
        "--rule",
        "every",
    ];
    let one = cherry(&args, &module);
    assert_eq!(one.code, Some(0), "{}", one.err);
    assert!(one.out.len() > 1 << 16, "{} bytes", one.out.len());
    for threads in ["1", "2", "3", "8", "64"] {
        let more = cherry(&[&args[..], &["--threads", threads]].concat(), &module);
        assert_eq!(more.code, Some(0), "{threads}: {}", more.err);
        assert!(more.out == one.out, "{threads} threads give other bytes");
        assert_eq!(more.err, one.err, "{threads} threads");
    }
    #[cfg(target_os = "linux")]
    if has_strace() {
        let more = [&args[..], &["--threads", "8"]].concat();
        if let (Some((_, one)), Some((_, mut eight))) =
            (opened(&args, &module), opened(&more, &module))
        {
            // The system's C library asks this when it makes the heap of a thread smaller. A
            // static build has another allocator.
            eight.retain(|path| path != "/proc/sys/vm/overcommit_memory");
            assert_eq!(one, eight, "threads open what one opens");
        }
    }
}

/// A script whose bodies, one for every function, are longer than a
/// pipe holds: thirty-two functions, each a loop of twenty-four statements.
#[cfg(unix)]
fn long_script() -> String {
    let mut source = String::new();
    for f in 0..32 {
        source.push_str(&format!(
            "pull sum{f}(n) {{\n  roll t = 0\n  for i in 0..n {{\n"
        ));
        for s in 0..24 {
            source.push_str(&format!("    t += i * i % {}\n", 7 + s));
        }
        source.push_str("  }\n  snuff t\n}\n");
    }
    source.push_str("exhale sum0(3)\n");
    source
}

/// A reader that has gone is a quiet exit: no line, and not the status
/// of an answer that was given.
///
/// The answer is longer than a pipe holds, and the test checks that
/// first, with a reader. A short answer can be written whole into the
/// pipe's buffer whenever some other process still holds the pipe's
/// reading end, and where a pipe is not made close-on-exec in one step
/// (macOS) a child another test starts at that moment does hold it: the
/// write then succeeds and the status is 0, which this test saw there
/// once. A long answer cannot be written while nobody reads, whoever
/// holds what: the writer waits, and is told the reader is gone when
/// the last holder is.
#[cfg(unix)]
#[test]
fn a_closed_standard_output_is_a_quiet_exit() {
    /// Twice what a pipe holds on Linux and on macOS.
    const LONGER_THAN_A_PIPE: usize = 128 * 1024;
    let module = module_of(&long_script());
    // By the back end that takes the most bytes for it.
    let every = ["bodies", "--arch", name(host()), "--rule", "every"];
    let every = [&every[..], &["--backend", "cranelift"]].concat();
    let read = cherry(&every, &module);
    assert!(
        answer(&read).len() > LONGER_THAN_A_PIPE,
        "the answer is {} bytes: a pipe could hold it, and the test would rest on nobody else holding the pipe",
        read.out.len()
    );
    let mut child = command(&every)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start cig-cherry");
    // Nobody reads its answer.
    drop(child.stdout.take());
    child.stdin.take().unwrap().write_all(&module).unwrap();
    let mut err = String::new();
    let status = match child.wait_timeout(Duration::from_secs(120)).expect("wait") {
        Some(s) => s,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            panic!("cig-cherry did not finish in 120 seconds");
        }
    };
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert_eq!((status.code(), err.as_str()), (Some(1), ""));
}

/// Recursive calls on ints and no loop: typed entries and no body.
const FIB: &str = include_str!("../bench/fib.cig");

/// The scripts `entries` is held to a compiled program on: typed
/// entries alone, a typed function of three loops, a typed entry beside
/// a body (the top level's loop: a function whose every call goes to
/// its entry has no body of its own), several rows of argument types a
/// function, typed functions that call one another, and bodies alone,
/// of a script whose code is another at another level. Each typed
/// function is one whose entry pays under the plan's rule: it has a
/// loop, runs nine instructions or more a call, or is called by
/// compiled code.
const SCRIPTS: [(&str, &str); 6] = [
    ("fib", FIB),
    (
        "ranges",
        include_str!("corpus/typed/loop-for-three-ranges.cig"),
    ),
    ("loops", LOOPS),
    ("mixed", include_str!("corpus/typed/long-mixed-rows.cig")),
    ("mutual", include_str!("corpus/typed/recursion-mutual.cig")),
    ("mandel", include_str!("../bench/mandel.cig")),
];

fn entries(source: &[u8], arch: Arch, more: &[&str]) -> Ran {
    let mut args = vec!["entries", "--arch", name(arch)];
    args.extend_from_slice(more);
    cherry(&args, source)
}

/// A script as `cig run` lowers it, made in this process: parsed,
/// checked with no extra name, and lowered under the file name `""` at
/// the default level, with the IR native code is compiled from.
fn lowered(source: &str) -> cigscript::lower::Lowered {
    let program = cigscript::syntax::parse(source).expect("the script parses");
    assert!(
        cigscript::check::check(&program, &[]).errors.is_empty(),
        "the script checks"
    );
    let kept = cigscript::lower::module_bytes(&program, "").expect("the script lowers");
    let lowered = cigscript::lower::lowered_with_cir(&program, "", cigscript::lower::DEFAULT_LEVEL)
        .expect("the script lowers with its IR");
    assert_eq!(lowered.bytes, kept, "one module either way");
    lowered
}

/// The module `cig` keeps for a script.
fn kept(source: &str) -> Vec<u8> {
    lowered(source).bytes
}

/// What the library gives for a script: `None` when it compiles no
/// entry and no body.
fn section_of(source: &str, rule: Rule, arch: Arch) -> Option<Vec<u8>> {
    let made = cig_codegen::script_section(&lowered(source), arch, rule, cig_codegen::Mode::SHIPS)
        .expect("the generator");
    match made.section.entries.is_empty() && made.section.bodies.is_empty() {
        true => None,
        false => Some(made.section.to_bytes().expect("a section")),
    }
}

/// A type as the report names it.
fn ty(t: cig_native::Ty) -> &'static str {
    match t {
        cig_native::Ty::Null => "null",
        cig_native::Ty::Bool => "bool",
        cig_native::Ty::Int => "int",
        cig_native::Ty::Float => "float",
    }
}

/// What `entries` writes for a script is what a compiled program
/// carries for it: for five scripts, the code, the entries, the sites
/// and the bodies of the answer are those of the section in the program
/// `cigcompile build --stage c` makes of the same text, and the two
/// differ in nothing but the module their footers name (a program's
/// module holds its script's name; the answer's holds `""`), and in the
/// ways in that only a run takes ([`a_programs_bodies_are_a_runs`]).
#[test]
fn entries_of_a_script_are_the_stage_c_section() {
    if !NATIVE {
        println!("skipped: `cigcompile build --stage c` makes no native code for this machine");
        return;
    }
    let (mut with_entries, mut with_bodies, mut with_both) = (0, 0, 0);
    let (mut same, mut alike) = (0, 0);
    for (script, source) in SCRIPTS {
        let (module, native) = built(script, source);
        let theirs = Section::parse(&native).expect("the program's section");
        assert_eq!(Some(theirs.module), bc::module_hash(&module), "{script}");
        let r = entries(source.as_bytes(), host(), &[]);
        let ours = Section::parse(answer(&r)).expect("a section");
        assert_eq!(ours.entries.len(), theirs.entries.len(), "{script}");
        same += a_programs_bodies_are_a_runs(script, &ours, &theirs);
        assert_eq!(
            (ours.arch, ours.rule),
            (theirs.arch, theirs.rule),
            "{script}"
        );
        assert_eq!(ours.rule, Rule::Loops, "{script}");
        assert_ne!(
            ours.module, theirs.module,
            "{script}: a program is lowered under its script's name"
        );
        // Where no body has another way in, nothing else differs: with
        // the program's module in its footer the answer is the program's
        // section, byte for byte.
        let ways = |s: &Section| -> Vec<Vec<u32>> {
            { body_codes(s).into_iter() }.map(|body| body.1).collect()
        };
        if ways(&ours) == ways(&theirs) {
            assert_eq!(ours.code, theirs.code, "{script}: the code");
            assert_eq!(ours.entries, theirs.entries, "{script}: the entries");
            assert_eq!(ours.sites, theirs.sites, "{script}: the sites");
            assert_eq!(ours.bodies, theirs.bodies, "{script}: the bodies");
            let renamed = Section {
                module: theirs.module,
                ..ours.clone()
            };
            assert_eq!(renamed.to_bytes().unwrap(), native, "{script}");
            alike += 1;
        }
        with_entries += usize::from(!ours.entries.is_empty());
        with_bodies += usize::from(!ours.bodies.is_empty());
        with_both += usize::from(!ours.entries.is_empty() && !ours.bodies.is_empty());
        if script == "fib" {
            assert!(
                !ours.entries.is_empty() && ours.bodies.is_empty(),
                "fib is typed entries alone: {} entries, {} bodies",
                ours.entries.len(),
                ours.bodies.len()
            );
        }
    }
    assert!(
        with_entries >= 3 && with_bodies >= 2 && with_both >= 1,
        "{with_entries} scripts with an entry, {with_bodies} with a body, {with_both} with both"
    );
    assert!(
        same >= 1 && alike >= 3,
        "{same} bodies and {alike} scripts are the same"
    );
}

/// The footer names the module `cig` keeps for the script: the text
/// lowered under the file name `""` at the default level, made here in
/// the test's own process.
#[test]
fn the_footer_names_the_module_cig_keeps() {
    for (script, source) in SCRIPTS.into_iter().chain([("plain", PLAIN)]) {
        let module = kept(source);
        let hash = bc::module_hash(&module).expect("a module");
        let r = entries(source.as_bytes(), host(), &[]);
        let bytes = answer(&r);
        let s = Section::parse(bytes).expect("a section");
        let t = Tables::parse(bytes).expect("its tables, as a runtime reads them");
        assert_eq!(s.module, hash, "{script}");
        assert_eq!(t.module, hash, "{script}");
        assert_eq!(s.arch, host(), "{script}");
        // Not the module of the same text under a name.
        let named = module_of(source);
        assert_ne!(bc::module_hash(&named), Some(s.module), "{script}");
        // Every entry and every body is for a function of that module.
        let count = functions(&bc::parse_module(&module).unwrap().main);
        for e in &s.entries {
            assert!((e.func as usize) < count, "{script}: entry of {}", e.func);
            assert_ne!(e.func, 0, "{script}: the top level has no entry");
        }
        for b in &s.bodies {
            assert!((b.func as usize) < count, "{script}: body of {}", b.func);
        }
    }
}

/// The answer is a function of the text and the arguments: the same
/// every time, wherever it is run from and whatever its environment
/// holds, and it is the library's.
#[test]
fn the_same_text_gives_the_same_bytes() {
    let elsewhere = tempfile::tempdir().unwrap();
    for (script, source) in SCRIPTS {
        let first = entries(source.as_bytes(), host(), &[]);
        let first = answer(&first);
        assert!(!first.is_empty(), "{script}");
        let second = entries(source.as_bytes(), host(), &[]);
        assert_eq!(first, answer(&second), "{script}: again");
        // From another folder, with nothing in its environment.
        let mut c = command(&["entries", "--arch", name(host())]);
        c.env_clear().current_dir(elsewhere.path());
        if let Some(root) = std::env::var_os("SystemRoot") {
            c.env("SystemRoot", root);
        }
        assert_eq!(
            first,
            answer(&run(c, source.as_bytes())),
            "{script}: elsewhere"
        );
        assert_eq!(
            Some(first),
            section_of(source, Rule::Loops, host()).as_deref(),
            "{script}: the library's function"
        );
    }
}

/// Nothing to compile answers with nothing: not an empty section.
#[test]
fn a_script_with_nothing_to_compile_gives_nothing() {
    for (case, source) in [("hello", HELLO), ("no text at all", "")] {
        let r = entries(source.as_bytes(), host(), &[]);
        assert_eq!(answer(&r), b"", "{case}");
        assert_eq!(section_of(source, Rule::Loops, host()), None, "{case}");
        let there = entries(source.as_bytes(), other(host()), &[]);
        assert_eq!(answer(&there), b"", "{case}");
    }
}

/// What `cig run` would not run as a module is refused with status 3,
/// in one line, before the generator: text that is not UTF-8, that does
/// not parse, that does not check, and a script the lowering declines.
#[test]
fn a_script_that_does_not_parse_or_check_is_status_three() {
    // Not UTF-8.
    let mut bytes = LOOPS.as_bytes().to_vec();
    bytes.extend_from_slice(b"exhale \"\xff\"\n");
    assert!(std::str::from_utf8(&bytes).is_err());
    // It does not parse.
    let syntax = "pull sum(n {\n  snuff n\n}\n";
    let parse = cigscript::syntax::parse(syntax).expect_err("it does not parse");
    // It parses and does not check.
    let unchecked = "exhale nobody_made_this + 1\n";
    let program = cigscript::syntax::parse(unchecked).expect("it parses");
    let check = cigscript::check::check(&program, &[]).errors;
    assert!(!check.is_empty(), "it does not check");
    // It parses and checks, and the lowering declines it: a function
    // called before a name it reads is declared.
    let declined = "main()\nstick LIMIT = 10\npull main() { exhale LIMIT }\n";
    let program = cigscript::syntax::parse(declined).expect("it parses");
    assert!(
        cigscript::check::check(&program, &[]).errors.is_empty(),
        "it checks"
    );
    let stop =
        match cigscript::lower::lowered_with_cir(&program, "", cigscript::lower::DEFAULT_LEVEL) {
            Ok(_) => panic!("the lowering takes it"),
            Err(stop) => stop,
        };
    assert!(!stop.bug, "declined, not a defect: {}", stop.what);
    let cases: [(&str, &[u8], &str); 4] = [
        ("bytes that are not UTF-8", &bytes, "UTF-8"),
        ("bad syntax", syntax.as_bytes(), &parse.message),
        (
            "a name nothing made",
            unchecked.as_bytes(),
            &check[0].message,
        ),
        (
            "a script the lowering declines",
            declined.as_bytes(),
            &stop.what,
        ),
    ];
    for (case, input, says) in cases {
        for rule in ["loops", "every"] {
            refused(&entries(input, host(), &["--rule", rule]), 3, says, case);
            let reported = entries(input, host(), &["--rule", rule, "--report"]);
            refused(&reported, 3, says, case);
        }
    }
}

/// `--report` adds its lines to standard error and changes no byte of
/// standard output; without it standard error is empty. A line for each
/// typed entry, a line for each body, a line for a function with
/// neither that says why, in function order, and then the totals.
#[test]
fn entries_reports_when_asked_and_only_then() {
    let (mut entry_lines, mut body_lines, mut none_lines) = (0, 0, 0);
    for (source, rule) in [
        (FIB, "loops"),
        (LOOPS, "loops"),
        (PLAIN, "loops"),
        (PLAIN, "every"),
        (HELLO, "loops"),
    ] {
        let quiet = entries(source.as_bytes(), host(), &["--rule", rule]);
        let said = entries(source.as_bytes(), host(), &["--rule", rule, "--report"]);
        assert_eq!(answer(&quiet), said.out.as_slice());
        assert_eq!(said.code, Some(0));
        let section = match said.out.is_empty() {
            true => None,
            false => Some(Section::parse(&said.out).unwrap()),
        };
        let typed: Vec<String> = section
            .iter()
            .flat_map(|s| &s.entries)
            .map(|e| {
                let args: Vec<&str> = e.args.iter().map(|t| ty(*t)).collect();
                format!("fn{} entry ({}) -> {}", e.func, args.join(", "), ty(e.ret))
            })
            .collect();
        let with_entry: Vec<u32> = section
            .iter()
            .flat_map(|s| &s.entries)
            .map(|e| e.func)
            .collect();
        let with_body: Vec<u32> = section
            .iter()
            .flat_map(|s| &s.bodies)
            .map(|b| b.func)
            .collect();
        let count = functions(&bc::parse_module(&kept(source)).unwrap().main);
        let neither: Vec<u32> = (0..count as u32)
            .filter(|f| !with_entry.contains(f) && !with_body.contains(f))
            .collect();
        let lines: Vec<&str> = said.err.lines().collect();
        let (total, per) = lines.split_last().expect("a line of totals");
        let (mut entry, mut body, mut none) = (Vec::new(), Vec::new(), Vec::new());
        let mut last = 0u32;
        for line in per {
            let (func, rest) = line
                .strip_prefix("fn")
                .and_then(|l| l.split_once(' '))
                .unwrap_or_else(|| panic!("{line:?}"));
            let func: u32 = func.parse().unwrap_or_else(|_| panic!("{line:?}"));
            assert!(func >= last, "in function order:\n{}", said.err);
            last = func;
            if rest.starts_with("entry ") {
                entry.push(line.to_string());
            } else if let Some(said) = rest.strip_prefix("body ") {
                assert!(body_bytes(said) > 0, "{line:?}");
                body.push(func);
            } else {
                let why = rest
                    .strip_prefix("none: ")
                    .unwrap_or_else(|| panic!("{line:?}"));
                assert!(!why.is_empty(), "{line:?}");
                none.push(func);
            }
        }
        assert_eq!(entry, typed, "the entries it names are the section's");
        assert_eq!(body, with_body, "the bodies it names are the section's");
        assert_eq!(none, neither, "a function with neither says why");
        assert_eq!(
            *total,
            format!(
                "total entries {} bodies {} functions {count} bytes {}",
                typed.len(),
                with_body.len(),
                section.as_ref().map_or(0, |s| s.code.len())
            )
        );
        entry_lines += entry.len();
        body_lines += body.len();
        none_lines += none.len();
    }
    assert!(
        entry_lines > 0 && body_lines > 0 && none_lines > 0,
        "each kind of line: {entry_lines} entry, {body_lines} body, {none_lines} none"
    );
}

/// `CIGCOMPILE_BODIES` is `cigcompile build`'s switch: here it changes
/// nothing, under either rule.
#[test]
fn cigcompile_bodies_changes_nothing_for_entries() {
    for source in [PLAIN, FIB] {
        for rule in ["loops", "every"] {
            let args = [
                "entries",
                "--arch",
                name(host()),
                "--rule",
                rule,
                "--report",
            ];
            let plain = cherry(&args, source.as_bytes());
            assert_eq!(plain.code, Some(0), "{}", plain.err);
            assert!(!plain.out.is_empty());
            for value in ["none", "loops", "every", "every-frame", "every-checked", ""] {
                let mut c = command(&args);
                c.env("CIGCOMPILE_BODIES", value);
                let r = run(c, source.as_bytes());
                assert_eq!(r.code, Some(0), "CIGCOMPILE_BODIES={value}: {}", r.err);
                assert_eq!(r.out, plain.out, "CIGCOMPILE_BODIES={value} --rule {rule}");
                assert_eq!(r.err, plain.err, "CIGCOMPILE_BODIES={value} --rule {rule}");
            }
        }
    }
}

/// `--rule` changes the bodies and leaves the typed entries as they
/// are, and the footer says which rule it was; the other architecture
/// gets the same entries, in its own code.
#[test]
fn entries_under_each_rule_and_for_each_architecture() {
    let default = entries(PLAIN.as_bytes(), host(), &[]);
    let loops = entries(PLAIN.as_bytes(), host(), &["--rule", "loops"]);
    assert_eq!(answer(&default), answer(&loops), "loops is the default");
    let every = entries(PLAIN.as_bytes(), host(), &["--rule", "every"]);
    assert_eq!(
        Some(answer(&every)),
        section_of(PLAIN, Rule::Every, host()).as_deref()
    );
    let (loops, every) = (
        Section::parse(answer(&loops)).unwrap(),
        Section::parse(answer(&every)).unwrap(),
    );
    assert_eq!((loops.rule, every.rule), (Rule::Loops, Rule::Every));
    assert!(
        every.bodies.len() > loops.bodies.len(),
        "{} under every, {} under loops",
        every.bodies.len(),
        loops.bodies.len()
    );
    assert_eq!(every.entries, loops.entries);
    assert_eq!(every.sites, loops.sites);

    let there = other(host());
    for source in [FIB, LOOPS] {
        let here = entries(source.as_bytes(), host(), &[]);
        let r = entries(source.as_bytes(), there, &[]);
        assert_eq!(
            Some(answer(&r)),
            section_of(source, Rule::Loops, there).as_deref()
        );
        let (here, away) = (
            Section::parse(answer(&here)).unwrap(),
            Section::parse(answer(&r)).unwrap(),
        );
        assert_eq!((here.arch, away.arch), (host(), there));
        assert_eq!(here.module, away.module);
        assert!(!away.entries.is_empty());
        let rows = |s: &Section| -> Vec<(u32, Vec<cig_native::Ty>, cig_native::Ty)> {
            s.entries
                .iter()
                .map(|e| (e.func, e.args.clone(), e.ret))
                .collect()
        };
        assert_eq!(rows(&here), rows(&away));
        assert_ne!(here.code, away.code);
    }
}

/// `entries` takes the options `bodies` takes and nothing else: no file
/// name, since the text comes on standard input.
#[test]
fn entries_usage_is_status_two() {
    let host = name(host());
    let cases: [(&[&str], &str); 8] = [
        (&["entries"], "--arch"),
        (&["entries", "--arch"], "--arch"),
        (&["entries", "--arch", "mips"], "mips"),
        (
            &["entries", "--arch", host, "--rule", "sometimes"],
            "sometimes",
        ),
        (&["entries", "--arch", host, "--arch", host], "--arch"),
        (&["entries", "--arch", host, "--quiet"], "--quiet"),
        (&["entries", "--arch", host, "script.cig"], "script.cig"),
        (&["entries", "bodies", "--arch", host], "bodies"),
    ];
    for (args, says) in cases {
        refused(&cherry(args, FIB.as_bytes()), 2, says, &format!("{args:?}"));
    }
    let r = cherry(&["--help"], b"");
    let said = String::from_utf8(answer(&r).to_vec()).unwrap();
    assert!(
        said.contains("cig-cherry entries --arch <x86-64|aarch64>"),
        "{said}"
    );
}

/// `entries` opens no file of its own either: what starting opens, in
/// the same order.
#[cfg(target_os = "linux")]
#[test]
fn entries_opens_no_file_of_its_own() {
    let has_strace = Command::new("strace")
        .arg("-V")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !has_strace {
        println!("skipped: strace is not installed");
        return;
    }
    let args = ["entries", "--arch", name(host()), "--report"];
    let plain = cherry(&args, LOOPS.as_bytes());
    assert_eq!(plain.code, Some(0), "{}", plain.err);
    assert!(!plain.out.is_empty());
    let Some((traced, paths)) = opened(&args, LOOPS.as_bytes()) else {
        return;
    };
    assert_eq!(
        (traced.code, &traced.out, &traced.err),
        (Some(0), &plain.out, &plain.err)
    );
    let Some(starting) = opened_by_starting() else {
        return;
    };
    assert_eq!(paths, starting, "compiling opens what starting opens");
}

// ----- a profile after the module or the text (`--profile <N>`) -------------

/// Three functions that each work on arguments of unknown type, so
/// each has a site a profile can give a guess, and a top level that
/// calls them. The numbers are the script's own, and the list is from
/// data: that it is one, only a record can say.
const GUESSED: &str = "pull add(x, y) { snuff x + y }\npull scale(x, y) { snuff x * y }\npull at(xs, i) { snuff xs[i] }\nexhale add(1, 2) + scale(2, 3) + at(json.parse(\"[4, 5, 6]\"), 1)\n";

/// A module's functions in the order the VM numbers them: the top
/// level, then each function's children after it.
fn in_order(module: &bc::Module) -> Vec<&bc::Function> {
    fn push<'a>(f: &'a bc::Function, out: &mut Vec<&'a bc::Function>) {
        out.push(f);
        for child in &f.children {
            push(child, out);
        }
    }
    let mut out = Vec::new();
    push(&module.main, &mut out);
    out
}

/// A profile of `module` (its bytes) with a record for each function
/// `which` picks: at every instruction `seen` gives a record for, that
/// record.
fn profile_of(
    module: &[u8],
    which: impl Fn(u32) -> bool,
    seen: impl Fn(bc::Op) -> Option<Seen>,
) -> Profile {
    let parsed = bc::parse_module(module).expect("a module");
    let mut functions = Vec::new();
    for (index, f) in (0u32..).zip(in_order(&parsed)) {
        if !which(index) {
            continue;
        }
        let (_, code) = bc::instr::decode_table(&f.instrs).expect("the function decodes");
        let sites = code
            .iter()
            .flatten()
            .filter_map(|d| seen(d.op).map(|seen| profile::Site { pc: d.pc, seen }))
            .collect();
        functions.push(profile::Function {
            sites,
            ..profile::Function::new(index, profile::Bucket::Reached)
        });
    }
    Profile {
        functions,
        ..Profile::new(bc::module_hash(module).expect("the module's hash"), 0, 0, 0)
    }
}

/// What a run that saw ints everywhere, and int indices into lists,
/// records: an operands record of one tag a side at every arithmetic,
/// comparison and index instruction.
fn ints_everywhere(op: bc::Op) -> Option<Seen> {
    everywhere(op, TagSet::INT)
}

/// [`ints_everywhere`] of a run that saw floats.
fn floats_everywhere(op: bc::Op) -> Option<Seen> {
    everywhere(op, TagSet::FLOAT)
}

fn everywhere(op: bc::Op, number: TagSet) -> Option<Seen> {
    use bc::Op;
    let (left, right) = match op {
        Op::ADD | Op::SUB | Op::MUL | Op::DIV | Op::MOD => (number, number),
        Op::ADDK | Op::SUBK | Op::MULK | Op::DIVK | Op::MODK => (number, number),
        Op::EQ | Op::LT | Op::LE | Op::EQK | Op::LTK | Op::LEK => (number, number),
        Op::EQJ | Op::NEJ | Op::LTJ | Op::LEJ => (number, number),
        Op::NEG => (number, TagSet::NONE),
        Op::GETINDEX | Op::SETINDEX => (TagSet::LIST, TagSet::INT),
        _ => return None,
    };
    let lists = Lists::NONE;
    Some(Seen::Operands { left, right, lists })
}

/// `before` and then `profile`'s bytes, and the count `--profile`
/// takes for them.
fn with_profile(before: &[u8], profile: &Profile) -> (Vec<u8>, String) {
    let bytes = profile.to_bytes().expect("the profile has bytes");
    let mut input = before.to_vec();
    input.extend_from_slice(&bytes);
    (input, bytes.len().to_string())
}

/// A profile handed over after the module is read from the end of
/// standard input, and the bodies are the library's for that module
/// and that profile: other bytes than with no profile, the same bodies
/// entered at the same places, and the same every time.
#[test]
fn a_profile_after_the_module_is_read_and_its_guesses_are_compiled() {
    let module = module_of(GUESSED);
    let profile = profile_of(&module, |_| true, ints_everywhere);
    let (input, count) = with_profile(&module, &profile);
    let parsed = bc::parse_module(&module).unwrap();
    let verified = bc::verify_module(&parsed).expect("the module verifies");
    let hash = bc::module_hash(&module).unwrap();
    for (rule, word) in [(Rule::Every, "every"), (Rule::Loops, "loops")] {
        let args = ["--rule", word, "--profile", count.as_str()];
        let r = bodies(&input, host(), &args);
        let from = answer(&r).to_vec();
        let made = cig_codegen::body_section_from(&verified, hash, rule, host(), Some(&profile))
            .expect("the generator");
        assert_eq!(from, made.bytes, "{word}: the library's, from the profile");
        assert_eq!(
            answer(&bodies(&input, host(), &args)),
            from,
            "{word}: again"
        );
        let plain = bodies(&module, host(), &["--rule", word]);
        let plain = answer(&plain).to_vec();
        if rule == Rule::Loops {
            // The plan gives this script no body, with a profile or
            // without: a profile changes no answer of the plan.
            assert_eq!((from.len(), plain.len()), (0, 0));
            continue;
        }
        assert_ne!(from, plain, "{word}: the guesses are other code");
        let (from, plain) = (
            Section::parse(&from).expect("a section"),
            Section::parse(&plain).expect("a section"),
        );
        assert_eq!(from.module, plain.module);
        assert_eq!(from.rule, plain.rule);
        let rows = |s: &Section| -> Vec<(u32, Vec<u32>)> {
            s.bodies
                .iter()
                .map(|b| (b.func, b.resumes.clone()))
                .collect()
        };
        assert_eq!(rows(&from), rows(&plain), "{word}: the same resume points");
    }
    // The arguments in another order, and the report asked for: the
    // same bytes.
    let r = cherry(
        &[
            "bodies",
            "--profile",
            &count,
            "--report",
            "--rule",
            "every",
            "--arch",
            name(host()),
        ],
        &input,
    );
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert_eq!(
        r.out,
        answer(&bodies(
            &input,
            host(),
            &["--rule", "every", "--profile", &count]
        ))
    );
    assert!(
        r.err.contains("total bodies 4 functions 4 bytes "),
        "{}",
        r.err
    );
    // For the other machine too.
    let there = bodies(
        &input,
        other(host()),
        &["--rule", "every", "--profile", &count],
    );
    let made =
        cig_codegen::body_section_from(&verified, hash, Rule::Every, other(host()), Some(&profile))
            .expect("the generator");
    assert_eq!(answer(&there), made.bytes);
}

/// `entries` takes a profile after the script's text, of the module
/// the text lowers to. The bodies are compiled from it; a typed entry
/// has no guess, so the entries and the sites are what they are with no
/// profile.
#[test]
fn a_profile_after_the_text_is_of_the_module_the_text_lowers_to() {
    let module = kept(GUESSED);
    let profile = profile_of(&module, |_| true, ints_everywhere);
    let (input, count) = with_profile(GUESSED.as_bytes(), &profile);
    let args = ["--rule", "every", "--profile", count.as_str()];
    let r = entries(&input, host(), &args);
    let from = answer(&r).to_vec();
    let made = cig_codegen::script_section_from(
        &lowered(GUESSED),
        host(),
        Rule::Every,
        cig_codegen::Mode::SHIPS,
        Some(&profile),
    )
    .expect("the generator");
    assert_eq!(from, made.section.to_bytes().expect("a section"));
    let plain = entries(GUESSED.as_bytes(), host(), &["--rule", "every"]);
    let plain = answer(&plain).to_vec();
    assert_ne!(from, plain, "the guesses are other code");
    let (from, plain) = (
        Section::parse(&from).unwrap(),
        Section::parse(&plain).unwrap(),
    );
    assert_eq!(
        Some(from.module),
        bc::module_hash(&module),
        "the kept module's hash"
    );
    assert_eq!(from.entries, plain.entries, "a typed entry has no guess");
    assert_eq!(from.sites, plain.sites);
    assert!(!from.entries.is_empty(), "the script has typed entries");
    // The typed entries' code comes first, and is the same bytes.
    let first_body = from.bodies.iter().map(|b| b.offset).min().expect("a body") as usize;
    assert_eq!(
        from.bodies.iter().map(|b| b.offset).min(),
        plain.bodies.iter().map(|b| b.offset).min()
    );
    assert_eq!(from.code[..first_body], plain.code[..first_body]);
    // A profile of the module under another name is of another module:
    // `bodies` takes it with that module, and `entries` refuses it.
    let named = module_of(GUESSED);
    let other = profile_of(&named, |_| true, ints_everywhere);
    let (input, count) = with_profile(GUESSED.as_bytes(), &other);
    let r = entries(&input, host(), &["--profile", &count]);
    refused(
        &r,
        3,
        "the profile is of another module",
        "the module under a name",
    );
    let hex = |hash: [u8; 32]| hash.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let (theirs, ours) = (hex(other.module), hex(bc::module_hash(&module).unwrap()));
    assert_ne!(theirs, ours);
    assert_eq!(
        r.err,
        format!("cig-cherry: the profile is of another module: it names {theirs}, and the module the script lowers to is {ours}\n")
    );
}

/// Without `--profile`, standard input is read as it always was: to
/// its end, as one module or one text. Bytes after the module are not a
/// profile nobody asked to read, and a profile that gives no guess
/// leaves every byte of the answer as it is with none.
#[test]
fn without_a_profile_standard_input_is_read_to_its_end_as_before() {
    let module = module_of(GUESSED);
    let profile = profile_of(&module, |_| true, ints_everywhere);
    let (input, count) = with_profile(&module, &profile);
    // The module and the profile with no `--profile`: not a module.
    let r = bodies(&input, host(), &["--rule", "every"]);
    refused(
        &r,
        3,
        "standard input is not a module",
        "a profile nobody asked for",
    );
    let kept_profile = profile_of(&kept(GUESSED), |_| true, ints_everywhere);
    let (text, _) = with_profile(GUESSED.as_bytes(), &kept_profile);
    let r = entries(&text, host(), &["--rule", "every"]);
    refused(
        &r,
        3,
        "standard input",
        "a profile after the text, not asked for",
    );
    // The module alone is the library's bodies, as before.
    let plain = bodies(&module, host(), &["--rule", "every"]);
    assert_eq!(
        Some(answer(&plain)),
        joined(&module, Rule::Every, host()).as_deref()
    );
    // A profile with no site, and one with no function, give no guess:
    // the answer is the answer with no profile, byte for byte.
    let no_function = Profile {
        functions: Vec::new(),
        ..profile.clone()
    };
    let no_site = profile_of(&module, |_| true, |_| None);
    for (what, p) in [("no function", &no_function), ("no site", &no_site)] {
        let (input, n) = with_profile(&module, p);
        let r = bodies(&input, host(), &["--rule", "every", "--profile", &n]);
        assert_eq!(answer(&r), answer(&plain), "{what}");
    }
    // The count is of the profile's bytes and nothing else: the same
    // input under the right count is accepted.
    let r = bodies(&input, host(), &["--rule", "every", "--profile", &count]);
    assert!(!answer(&r).is_empty());
}

/// What is refused of a profile, each with status 3, nothing on
/// standard output and one line that says why: a count of no byte, a
/// count larger than standard input, bytes that do not read as a
/// profile, and a profile of another module, with both hashes.
#[test]
fn a_profile_that_is_not_one_or_not_this_modules_is_refused() {
    let module = module_of(GUESSED);
    let profile = profile_of(&module, |_| true, ints_everywhere);
    let bytes = profile.to_bytes().unwrap();
    let (input, count) = with_profile(&module, &profile);
    let ask =
        |input: &[u8], count: &str| bodies(input, host(), &["--rule", "every", "--profile", count]);
    // `--profile 0`: no byte is no profile. Leaving `--profile` out is
    // how no profile is said.
    refused(
        &ask(&module, "0"),
        3,
        "the last 0 bytes of standard input do not read as a profile: it ends inside its header, at byte 0",
        "--profile 0",
    );
    // More bytes than standard input holds.
    let more = (input.len() + 1).to_string();
    refused(
        &ask(&input, &more),
        3,
        &format!(
            "`--profile {more}` counts more bytes than standard input holds, which is {}",
            input.len()
        ),
        "a count past the input",
    );
    refused(
        &ask(b"", "1"),
        3,
        "counts more bytes than standard input holds, which is 0",
        "no input",
    );
    // The whole input is the profile: no module comes before it.
    refused(
        &ask(&bytes, &count),
        3,
        "standard input holds nothing before the profile",
        "a profile alone",
    );
    // A count one short takes the profile's first byte for the
    // module's last; one long takes the module's last for the profile's
    // first. Neither is accepted.
    for off in [bytes.len() - 1, bytes.len() + 1] {
        let r = ask(&input, &off.to_string());
        assert_eq!(r.code, Some(3), "a count of {off}: {}", r.err);
        assert!(r.out.is_empty());
    }
    // Bytes that do not read: cut short, one more at the end, a
    // reserved flag set, another format, and no profile at all.
    let cut = &bytes[..bytes.len() - 1];
    let mut longer = bytes.clone();
    longer.push(0);
    let mut flagged = bytes.clone();
    flagged[10] = 1;
    for (what, profile, says) in [
        ("cut short", cut, "it ends inside a record"),
        ("a byte more", &longer[..], "bytes follow its last record"),
        ("a flag", &flagged[..], "a reserved flag is set, at byte 10"),
        (
            "a module for a profile",
            &module[..],
            "it does not start as a profile does, at byte 0",
        ),
    ] {
        let mut input = module.clone();
        input.extend_from_slice(profile);
        let r = ask(&input, &profile.len().to_string());
        refused(&r, 3, says, what);
        assert!(
            r.err.contains(&format!(
                "the last {} bytes of standard input do not read as a profile",
                profile.len()
            )),
            "{what}: {:?}",
            r.err
        );
    }
    // A profile of another format, the one before this and the one
    // after: refused with both numbers, whatever follows the number.
    for other in [profile::FORMAT - 1, profile::FORMAT + 1] {
        let mut told = bytes.clone();
        told[8..10].copy_from_slice(&other.to_le_bytes());
        let mut input = module.clone();
        input.extend_from_slice(&told);
        refused(
            &ask(&input, &told.len().to_string()),
            3,
            &format!(
                "the last {} bytes of standard input are a profile of format {other}, and this compiler reads format {}",
                told.len(),
                profile::FORMAT
            ),
            "another format",
        );
    }
    // Another module's profile, however well it reads: refused, with
    // the hash it names and the hash of the module it came with.
    let other = module_of(LOOPS);
    let theirs = profile_of(&other, |_| true, ints_everywhere);
    let (input, n) = with_profile(&module, &theirs);
    let r = ask(&input, &n);
    let hex = |m: &[u8]| -> String {
        bc::module_hash(m)
            .unwrap()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    assert_eq!(
        r.err,
        format!(
            "cig-cherry: the profile is of another module: it names {}, and the module on standard input is {}\n",
            hex(&other),
            hex(&module)
        )
    );
    refused(
        &r,
        3,
        "the profile is of another module",
        "another module's profile",
    );
    // The module's own refusals come as they did, whatever follows it:
    // a module that does not parse is said before its profile is read.
    let mut broken = module.clone();
    let last = broken.len() - 1;
    broken[last] ^= 0xff;
    let (input, n) = with_profile(&broken, &profile);
    refused(
        &ask(&input, &n),
        3,
        "standard input is not a module",
        "a broken module",
    );
    // `entries`: the same refusals of the same bytes.
    let text = GUESSED.as_bytes();
    let r = entries(text, host(), &["--profile", "0"]);
    refused(
        &r,
        3,
        "the last 0 bytes of standard input do not read as a profile",
        "entries --profile 0",
    );
    let r = entries(text, host(), &["--profile", &(text.len() + 1).to_string()]);
    refused(
        &r,
        3,
        "counts more bytes than standard input holds",
        "entries, a count past the input",
    );
    let mut input = text.to_vec();
    input.extend_from_slice(cut);
    let r = entries(&input, host(), &["--profile", &cut.len().to_string()]);
    refused(
        &r,
        3,
        "do not read as a profile: it ends inside a record",
        "entries, cut short",
    );
    // A script that does not parse is refused as it was, before its
    // profile is looked at.
    let (input, n) = with_profile(b"roll = = 1\n", &profile);
    refused(
        &entries(&input, host(), &["--profile", &n]),
        3,
        "the script does not parse",
        "entries, no script",
    );
    // The command line: a count is decimal digits, given once.
    let host = name(host());
    for (args, says) in [
        (
            &["bodies", "--arch", host, "--profile"][..],
            "`--profile` needs a value",
        ),
        (
            &["bodies", "--arch", host, "--profile", "p.cigprof"],
            "`--profile p.cigprof` is not a count of bytes",
        ),
        (
            &["bodies", "--arch", host, "--profile", "-1"],
            "`--profile -1` is not a count of bytes",
        ),
        (
            &["entries", "--arch", host, "--profile", "0x10"],
            "`--profile 0x10` is not a count of bytes",
        ),
        (
            &[
                "entries",
                "--arch",
                host,
                "--profile",
                "1",
                "--profile",
                "1",
            ],
            "`--profile` is given twice",
        ),
        (&["--versions", "--profile", "1"], "--versions"),
    ] {
        refused(&cherry(args, &module), 2, says, &format!("{args:?}"));
    }
    let help = cherry(&["--help"], b"");
    let said = String::from_utf8(answer(&help).to_vec()).unwrap();
    assert!(said.contains("[--profile <N>]"), "{said}");
    assert!(
        said.contains("the last N bytes of standard input are a profile"),
        "{said}"
    );
}

/// A body from a profile differs from the body of a run that met nothing of
/// note only where the profile says what was there: a record of one function's sites
/// changes that function's code and that of whoever has it in place, and
/// no other body's, unless all calls of it say already what it gets. Every
/// body is entered where it was. A record of two kinds, or of a pair with no inline form, gives
/// no guess and still says what to expect there. One of a field or a method
/// says nothing of an instruction that reads neither, and a call's nothing
/// at all: those change no byte.
///
/// That there were runs says something by itself. A list out of a JSON text is one of values in a
/// program that's compiled with no profile. Where it was made by runs the list lies as its items do,
/// and an instruction that no record names is one that none of them came to (decision 0057). So
/// whoever looks into such a list has other code.
#[test]
fn a_body_from_a_profile_differs_only_where_the_profile_says_what_was_there() {
    let module = module_of(GUESSED);
    let plain = bodies(&module, host(), &["--rule", "every"]);
    let plain_bytes = answer(&plain).to_vec();
    let plain = Section::parse(&plain_bytes).expect("a section");
    let plain_codes = body_codes(&plain);
    assert_eq!(plain_codes.len(), 4, "the top level and three functions");
    let from = |profile: &Profile| -> Vec<u8> {
        let (input, count) = with_profile(&module, profile);
        let r = bodies(&input, host(), &["--rule", "every", "--profile", &count]);
        answer(&r).to_vec()
    };
    // Runs that met nothing that says anything: a field's record, of an operation. `at` (3) looks
    // into the list, and the top level has it in place.
    let of_an_operation = |op: bc::Op| {
        ints_everywhere(op).map(|_| Seen::Field {
            shapes: vec![vec!["x".to_string()]],
            more: false,
        })
    };
    let ran_bytes = from(&profile_of(&module, |_| true, of_an_operation));
    let ran_codes = body_codes(&Section::parse(&ran_bytes).expect("a section"));
    assert_eq!(ran_codes.len(), plain_codes.len());
    for (ours, theirs) in ran_codes.iter().zip(&plain_codes) {
        let is_other = ours.2 != theirs.2;
        assert_eq!((ours.0, &ours.1), (theirs.0, &theirs.1), "fn{}", ours.0);
        assert_eq!(is_other, [0, 3].contains(&ours.0), "fn{}'s code", ours.0);
    }
    // One function's record at a time: `add` (1), `scale` (2), `at` (3), of floats
    // where the script's own calls give ints. The top level has all three in place.
    // Every call there is gives the first two ints, so their bodies ask for those where
    // they are entered (decision 0038), and no record says more. `at` takes a list, which
    // only the record says.
    for only in 1u32..=3 {
        let bytes = from(&profile_of(&module, |f| f == only, floats_everywhere));
        let codes = body_codes(&Section::parse(&bytes).expect("a section"));
        assert_eq!(codes.len(), ran_codes.len());
        for (ours, theirs) in codes.iter().zip(&ran_codes) {
            assert_eq!(
                (ours.0, &ours.1),
                (theirs.0, &theirs.1),
                "fn{}: entered where it was",
                ours.0
            );
            assert_eq!(
                ours.2 != theirs.2,
                only == 3 && (ours.0 == 3 || ours.0 == 0),
                "fn{}'s code, with a record of fn{only} alone",
                ours.0
            );
        }
    }
    // Records that give no guess, at the same instructions. What the operands were
    // is worth something all the same.
    let (int, float, text) = (TagSet::INT, TagSet::FLOAT, TagSet::STR);
    const NO_LISTS: Lists = Lists::NONE;
    let sets = |left: TagSet, right: TagSet| {
        Some(Seen::Operands {
            left,
            right,
            lists: NO_LISTS,
        })
    };
    let guessable = |op: bc::Op| ints_everywhere(op).is_some();
    type Says = Box<dyn Fn(bc::Op) -> Option<Seen>>;
    let either = int.join(float);
    for (what, of) in [
        ("two tags in a set", either),
        ("a pair with no inline form", text),
    ] {
        let says = |op| guessable(op).then(|| sets(of, of)).flatten();
        let bytes = from(&profile_of(&module, |_| true, says));
        assert_ne!(bytes, ran_bytes, "{what}");
    }
    let none: Vec<(&str, Says)> = vec![
        (
            "a call's record",
            Box::new(move |op| {
                guessable(op).then_some(Seen::Call {
                    callees: vec![1],
                    more: false,
                })
            }),
        ),
        (
            "a method's record of an operation",
            Box::new(move |op| {
                guessable(op).then_some(Seen::Method {
                    receiver: int,
                    lists: NO_LISTS,
                })
            }),
        ),
        (
            "records of the instructions that have no guess",
            Box::new(move |op| {
                (!guessable(op) && op != bc::Op::NOP)
                    .then(|| sets(int, int))
                    .flatten()
            }),
        ),
    ];
    for (what, says) in &none {
        let profile = profile_of(&module, |_| true, says);
        assert!(
            profile.functions.iter().any(|f| !f.sites.is_empty()),
            "{what}: the profile holds records"
        );
        assert_eq!(from(&profile), ran_bytes, "{what}");
    }
}

/// With a profile on standard input the executable still opens no
/// file of its own: what it opens is what starting opens.
#[cfg(target_os = "linux")]
#[test]
fn it_opens_no_file_for_a_profile() {
    let has_strace = Command::new("strace")
        .arg("-V")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !has_strace {
        println!("skipped: strace is not installed");
        return;
    }
    let module = module_of(GUESSED);
    let profile = profile_of(&module, |_| true, ints_everywhere);
    let (input, count) = with_profile(&module, &profile);
    let args = [
        "bodies",
        "--arch",
        name(host()),
        "--rule",
        "every",
        "--profile",
        count.as_str(),
    ];
    let plain = cherry(&args, &input);
    assert_eq!(plain.code, Some(0), "{}", plain.err);
    let Some((traced, paths)) = opened(&args, &input) else {
        return;
    };
    assert_eq!((traced.code, &traced.out), (Some(0), &plain.out));
    let Some(starting) = opened_by_starting() else {
        return;
    };
    assert_eq!(paths, starting, "a profile opens what starting opens");
}

// ----- what earlier builds lost (decision 0010, section 5) -------------------

/// [`GUESSED`]'s module under `name`, a profile of ints everywhere, and
/// that profile with marks: a `left` where `add` (fn1) holds a register
/// across, the resume point of `scale` (fn2) closed, and three lost
/// builds of `at` (fn3).
fn guessed_and_marked(name: &str) -> (Vec<u8>, Profile, Profile) {
    let program = cigscript::syntax::parse(GUESSED).expect("the script parses");
    let module = cigscript::lower::module_bytes(&program, name).expect("the script lowers");
    let parsed = bc::parse_module(&module).expect("a module");
    let seen = profile_of(&module, |_| true, ints_everywhere);
    let built =
        cig_codegen::built_from(&parsed, Rule::Every, cig_codegen::Mode::SHIPS, Some(&seen));
    let across = built[1]
        .held
        .first()
        .expect("`add` holds a register")
        .across[0];
    let mut marked = seen.clone();
    for f in &mut marked.functions {
        match f.index {
            1 => f.left.push(profile::Left {
                pc: across,
                count: 1,
            }),
            2 => f.closed.push(0),
            3 => f.lost = 3,
            _ => {}
        }
    }
    (module, seen, marked)
}

/// `--report` says of a function a mark narrowed, or left with no
/// body, which mark and where: after the body's size, or after the
/// reason, each clause behind a semicolon. They are the library's
/// words (`BodyOutcome::narrowed`), and a function no mark touched
/// says what it said.
#[test]
fn the_report_says_what_a_mark_took_and_where() {
    let (module, seen, marked) = guessed_and_marked("script.cig");
    let parsed = bc::parse_module(&module).expect("a module");
    let report = |p: &Profile| {
        let (input, n) = with_profile(&module, p);
        let r = bodies(
            &input,
            host(),
            &["--rule", "every", "--report", "--profile", &n],
        );
        assert_eq!(r.code, Some(0), "{}", r.err);
        r.err.lines().map(str::to_string).collect::<Vec<_>>()
    };
    // The control: with no mark a line is a body and its size, of the top
    // level, which calls the others, the calls it has in place, and at how
    // many sites it takes the runs at their word (decision 0047).
    let sites = |n: usize| match n {
        0 => String::new(),
        1 => "; lean at 1 site".to_string(),
        n => format!("; lean at {n} sites"),
    };
    let from = |p: &Profile| {
        let (rule, ships) = (Rule::Every, cig_codegen::Mode::SHIPS);
        cig_codegen::bodies_from(&parsed, rule, host(), ships, Some(p)).expect("the generator")
    };
    let plain = report(&seen);
    for (i, (line, o)) in plain.iter().zip(&from(&seen).report).enumerate() {
        let calls = if i == 0 { "; 3 calls in place" } else { "" };
        assert!(!o.lean.is_empty(), "{o:?}");
        let lean = sites(o.lean.len());
        assert_eq!(*line, format!("fn{i} body {}{calls}{lean}", o.code_bytes));
    }
    let made = from(&marked);
    let said = report(&marked);
    // It has `at` in place, which lost, and takes the list there for whatever comes. So its size
    // is another one.
    let but_its_size = |line: &str| {
        let (name, rest) = line.split_once(" body ").expect("it has a body");
        let more = rest.split_once(';').map(|(_, more)| more.to_string());
        (name.to_string(), more)
    };
    let top = [&said[0], &plain[0]].map(|line| but_its_size(line));
    assert_eq!(top[0], top[1], "the top level has no mark");
    let o = &made.report[1];
    assert_eq!(o.narrowed.len(), 1, "{o:?}");
    assert!(
        o.narrowed[0].contains("held on no guess: a guess left at pc "),
        "{o:?}"
    );
    // A guess that left says where, and the sum is somewhere else.
    let lean = sites(o.lean.len());
    assert_eq!(
        said[1],
        format!("fn1 body {}{lean}; {}", o.code_bytes, o.narrowed[0])
    );
    let o = &made.report[2];
    assert!(o.lean.is_empty(), "it lost a way in: {o:?}");
    assert_eq!(
        said[2],
        format!(
            "fn2 body {}; {}",
            o.code_bytes,
            o.narrowed.first().expect("a clause")
        )
    );
    assert!(
        said[2].ends_with("compiled with no guess: the resume point at pc 0 was closed"),
        "{}",
        said[2]
    );
    assert_eq!(said[3], "fn3 none: 3 builds of it lost, so it gets no body");
    // `entries` says a body's line the same way. The profile is of the
    // module the text lowers to.
    let (_, _, marked) = guessed_and_marked("");
    let (input, n) = with_profile(GUESSED.as_bytes(), &marked);
    let r = entries(
        &input,
        host(),
        &["--rule", "every", "--report", "--profile", &n],
    );
    assert_eq!(r.code, Some(0), "{}", r.err);
    let body = r
        .err
        .lines()
        .find(|line| line.starts_with("fn1 body "))
        .expect("`add` has a body");
    assert!(
        body.contains("; ") && body.contains("held on no guess: a guess left at pc "),
        "{body}"
    );
}

/// The bytes a compiler is handed are the bytes an entry's recorded
/// hash is of: a profile with no judging and no maker's name, its marks
/// with it. Those are taken, marks and all, and the answer is a function
/// of them. A profile that says what was judged of it or names a maker is
/// not what `cig` hands over, and is refused with status 3, whatever else
/// it holds.
#[test]
fn a_profile_is_taken_as_a_compiler_is_handed_it_and_no_other_way() {
    let (module, seen, marked) = guessed_and_marked("script.cig");
    let ask = |p: &Profile| {
        let (input, n) = with_profile(&module, p);
        bodies(&input, host(), &["--rule", "every", "--profile", &n])
    };
    // Handed with its marks under no name: taken, the same every time,
    // and not the answer of the profile without them.
    assert_eq!(marked, marked.for_compiler());
    let from_marked = answer(&ask(&marked)).to_vec();
    assert_eq!(answer(&ask(&marked)), from_marked);
    assert_ne!(answer(&ask(&seen)), from_marked);
    // What a kept file holds beyond that is refused.
    let judged = "it says what was last judged of it";
    for (what, profile, says) in [
        (
            "a judging and a maker",
            Profile {
                judged: [2; 32],
                maker: [7; 32],
                ..marked.clone()
            },
            judged,
        ),
        (
            "a judging alone",
            Profile {
                judged: [1; 32],
                ..marked.clone()
            },
            judged,
        ),
        (
            "a maker",
            Profile {
                maker: [7; 32],
                ..marked.clone()
            },
            "it names the compiler its marks are of",
        ),
    ] {
        assert!(
            profile.to_bytes().is_ok(),
            "{what}: a profile its reader takes"
        );
        refused(
            &ask(&profile),
            3,
            &format!("the profile is not as a compiler is handed one: {says}"),
            what,
        );
        // As `cig` hands it, it is the profile above, byte for byte.
        assert_eq!(
            profile.for_compiler().to_bytes().unwrap(),
            marked.to_bytes().unwrap(),
            "{what}"
        );
    }
    // `entries` reads a profile the same way.
    let (_, _, marked) = guessed_and_marked("");
    let kept = Profile {
        judged: [1; 32],
        ..marked.clone()
    };
    let (input, n) = with_profile(GUESSED.as_bytes(), &kept);
    refused(
        &entries(&input, host(), &["--profile", &n]),
        3,
        "the profile is not as a compiler is handed one: it says what was last judged of it",
        "entries",
    );
    let (input, n) = with_profile(GUESSED.as_bytes(), &marked);
    let r = entries(&input, host(), &["--profile", &n]);
    assert_eq!(r.code, Some(0), "{}", r.err);
}

// ----- `--auto`: only what pays by the profile's volume (decision 0010, "What pays") -----

/// Three pulls that take a list, so none has a typed entry: `hot`
/// (fn1) and `cold` (fn2) with a loop each, `both` (fn3) with two.
const VOLUME: &str = "pull hot(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 7\n  }\n  snuff t + xs[0]\n}\npull cold(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 5\n  }\n  snuff t + xs[0]\n}\npull both(xs, n) {\n  roll t = 0\n  for i in 0..n {\n    t += i * i % 3\n  }\n  for j in 0..n {\n    t += j * j % 11\n  }\n  snuff t + xs[0]\n}\nexhale hot([1], 1000) + cold([1], 10) + both([1], 5)\n";

/// The quantum of a `cig run`: the steps between two samples.
const QUANTUM: u32 = 16_381;

/// A profile of `module` as a sampled run keeps one, measured with
/// `quantum`: for each function `bucket` gives one, that bucket of
/// samples at a `steps` every turn of each of its loops runs.
fn sampled(module: &[u8], quantum: u32, bucket: impl Fn(u32) -> Option<u8>) -> Profile {
    let parsed = bc::parse_module(module).expect("a module");
    let hash = bc::module_hash(module).expect("the module's hash");
    let none = Profile::new(hash, quantum, 256, 4);
    let mut functions: Vec<profile::Function> = Vec::new();
    for row in cig_codegen::volumes(&parsed, &none) {
        let (Some(_), Some(bucket)) = (row.span, bucket(row.func)) else {
            continue;
        };
        let pc = *row.every.first().expect("a loop counts a step every turn");
        if functions.last().map(|f| f.index) != Some(row.func) {
            let samples = profile::Bucket::Samples(bucket);
            functions.push(profile::Function::new(row.func, samples));
        }
        let f = functions.last_mut().expect("the function's record");
        f.loops.push(profile::Loop { pc, bucket });
        f.loops.sort_by_key(|l| l.pc);
    }
    Profile { functions, ..none }
}

/// A count as the report writes it: a comma between each three digits.
fn grouped(n: i128) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out: Vec<String> = Vec::new();
    let mut rest = digits.as_str();
    while rest.len() > 3 {
        let (head, tail) = rest.split_at(rest.len() - 3);
        out.insert(0, tail.to_string());
        rest = head;
    }
    out.insert(0, rest.to_string());
    format!("{}{}", if n < 0 { "-" } else { "" }, out.join(","))
}

/// `--auto` is of a profile and of the plan's rule: without `--profile`
/// and with another rule it is a usage error, and nothing is compiled.
#[test]
fn auto_needs_a_profile_and_the_plans_rule() {
    let module = kept(VOLUME);
    let (input, count) = with_profile(VOLUME.as_bytes(), &sampled(&module, QUANTUM, |_| Some(20)));
    let arch = name(host());
    for command in ["entries", "bodies"] {
        refused(
            &cherry(&[command, "--arch", arch, "--auto"], VOLUME.as_bytes()),
            2,
            "`--auto` needs `--profile <N>`",
            command,
        );
        let every = [
            command,
            "--arch",
            arch,
            "--rule",
            "every",
            "--profile",
            &count,
            "--auto",
        ];
        refused(
            &cherry(&every, &input),
            2,
            "`--auto` weighs the plan's rule",
            command,
        );
    }
    // The plan's rule by its name is the same question.
    let named = [
        "entries",
        "--arch",
        arch,
        "--auto",
        "--rule",
        "loops",
        "--profile",
        &count,
    ];
    let plain = ["entries", "--arch", arch, "--auto", "--profile", &count];
    assert_eq!(
        answer(&cherry(&named, &input)),
        answer(&cherry(&plain, &input))
    );
}

/// What `--auto` keeps has the bytes it has without `--auto`: every
/// function where all of them pay, so the whole answer is the same,
/// and each body that stays where one is left out. Both commands.
#[test]
fn auto_keeps_what_pays_with_the_bytes_it_has_without_it() {
    let module = kept(VOLUME);
    let all = sampled(&module, QUANTUM, |_| Some(20));
    let two = sampled(&module, QUANTUM, |func| (func != 2).then_some(20));
    for (command, before) in [
        ("entries", VOLUME.as_bytes()),
        ("bodies", module.as_slice()),
    ] {
        let ask = |profile: &Profile, more: &[&str]| {
            let (input, count) = with_profile(before, profile);
            let mut args = vec![command, "--arch", name(host()), "--profile", count.as_str()];
            args.extend_from_slice(more);
            cherry(&args, &input)
        };
        let (plain, auto) = (ask(&all, &[]), ask(&all, &["--auto"]));
        let funcs = |bytes: &[u8]| -> Vec<u32> {
            let s = Section::parse(bytes).expect("a section");
            s.bodies.iter().map(|b| b.func).collect()
        };
        assert_eq!(
            funcs(answer(&plain)),
            [1, 2, 3],
            "{command}: the plan's bodies"
        );
        assert_eq!(answer(&auto), answer(&plain), "{command}: all of them pay");
        let (plain, auto) = (ask(&two, &[]), ask(&two, &["--auto"]));
        let ours = Section::parse(answer(&auto)).expect("a section");
        let theirs = Section::parse(answer(&plain)).expect("a section");
        assert_eq!(
            funcs(answer(&auto)),
            [1, 3],
            "{command}: `cold` is left out"
        );
        assert_eq!(funcs(answer(&plain)), [1, 2, 3], "{command}");
        let kept: Vec<_> = body_codes(&theirs)
            .into_iter()
            .filter(|(func, _, _)| *func != 2)
            .collect();
        assert_eq!(body_codes(&ours), kept, "{command}: byte for byte");
        assert_eq!((ours.module, ours.rule), (theirs.module, theirs.rule));
        // The same answer every time.
        assert_eq!(answer(&ask(&two, &["--auto"])), answer(&auto), "{command}");
    }
}

/// A script whose work is one loop in a function called once.
const ONE_CALL: &str = "pull work(n) {\n  roll t = 0\n  roll j = 0\n  while j < n {\n    t = (t * 31 + j) % 1000003\n    j += 1\n  }\n  snuff t\n}\nexhale work(60000000)\n";

/// `--running` gives a function the run is in a body beside its typed entry,
/// on either command, and changes nothing for the others.
#[test]
fn running_gives_what_a_run_is_in_a_way_into_its_loop() {
    let module = kept(ONE_CALL);
    let profile = sampled(&module, QUANTUM, |_| Some(20));
    let ask = |command: &str, more: &[&str]| {
        let before = match command {
            "entries" => ONE_CALL.as_bytes(),
            _ => module.as_slice(),
        };
        let (input, count) = with_profile(before, &profile);
        let args = [
            command,
            "--arch",
            name(host()),
            "--profile",
            &count,
            "--auto",
        ];
        cherry(&[&args[..], more].concat(), &input)
    };
    let funcs = |ran: &Ran| -> (usize, Vec<u32>) {
        let s = Section::parse(answer(ran)).expect("a section");
        (s.entries.len(), s.bodies.iter().map(|b| b.func).collect())
    };
    assert_eq!(funcs(&ask("entries", &[])), (1, vec![]));
    assert_eq!(funcs(&ask("entries", &["--running", "0,1"])), (1, vec![1]));
    assert_eq!(funcs(&ask("entries", &["--running", "0"])), (1, vec![]));
    // With no typed entry there is a body in any case.
    assert_eq!(funcs(&ask("bodies", &["--running", "1"])), (0, vec![1]));
    // A function the module does not have is refused, with how many it has.
    for command in ["entries", "bodies"] {
        let ran = ask(command, &["--running", "0,2"]);
        let why = "`--running` names function 2, and the module has 2";
        assert_eq!(ran.code, Some(3), "{command}: {}", ran.err);
        assert!(ran.out.is_empty(), "{command}");
        assert!(ran.err.contains(why), "{command}: {}", ran.err);
    }
}

/// `--report` under `--auto` adds a line for each function weighed
/// (what its code saves and carries a run, and what came of it) and
/// one for the script with what is paid once, after the lines it has
/// without `--auto`; the numbers are the library's, and standard
/// output is the same with the report and without.
#[test]
fn auto_reports_a_line_a_function_and_one_for_the_script() {
    let module = kept(VOLUME);
    let two = sampled(&module, QUANTUM, |func| (func != 2).then_some(20));
    let (input, count) = with_profile(VOLUME.as_bytes(), &two);
    let quiet = entries(&input, host(), &["--profile", &count, "--auto"]);
    let said = entries(&input, host(), &["--profile", &count, "--auto", "--report"]);
    assert_eq!(said.code, Some(0), "{}", said.err);
    assert_eq!(
        said.out,
        answer(&quiet),
        "the report changes no byte of the answer"
    );
    let (_, judged) =
        cig_codegen::script_section_auto(&lowered(VOLUME), host(), cig_codegen::Mode::SHIPS, &two)
            .expect("the generator");
    assert!(judged.pays);
    let mut want = String::new();
    for w in &judged.functions {
        let came = match w.compiled {
            true => "compiled".to_string(),
            false => format!("left out, {}", w.why),
        };
        want.push_str(&format!(
            "fn{} auto saves {} carries {}: {came}\n",
            w.func,
            grouped(w.saves.into()),
            grouped(w.carries.into())
        ));
    }
    want.push_str(&format!(
        "auto saves {} carries {} costs {}: pays\n",
        grouped(judged.saves.into()),
        grouped(judged.carries.into()),
        grouped(judged.costs.into())
    ));
    let lines: Vec<&str> = said.err.lines().collect();
    let auto: String = lines
        .iter()
        .filter(|l| l.starts_with("auto ") || l.contains(" auto saves "))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(auto, want);
    assert!(said.err.ends_with(&want), "they come last:\n{}", said.err);
    // What they say, in the words of the interface.
    assert!(lines
        .iter()
        .any(|l| l.starts_with("fn1 auto saves ") && l.ends_with(": compiled")));
    assert!(lines.contains(
        &"fn2 auto saves 0 carries 0: left out, the profile has no sample in what would be machine code"
    ));
    assert!(lines
        .iter()
        .any(|l| l.starts_with("fn3 auto saves ") && l.ends_with(": compiled")));
    let hot = judged.functions.iter().find(|w| w.func == 1).expect("fn1");
    assert!(
        hot.saves >= 1_000_000 && grouped(hot.saves.into()).contains(','),
        "{hot:?}"
    );
    // The lines it has without `--auto` are there before them, and the
    // function left out says so where it said its body's size.
    assert!(
        lines.iter().any(|l| l.starts_with("fn1 body ")),
        "{}",
        said.err
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("fn2 none: by the profile's volume")),
        "{}",
        said.err
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("total entries 0 bodies 2 ")),
        "{}",
        said.err
    );
}

/// Where nothing pays the answer is a section the runtime's reader
/// takes, with no code, no entry and no body, that names the module:
/// status 0 and nothing said. A script too short to pay for its warm (one
/// sample, of a quarter of the steps), and a profile with no sample in any loop. What cannot be answered
/// stays a refusal with its status and its line, and no byte.
#[test]
fn auto_answers_a_section_with_no_code_where_nothing_pays() {
    let module = kept(VOLUME);
    let hash = bc::module_hash(&module).expect("the module's hash");
    let short = sampled(&module, QUANTUM / 4, |func| (func == 1).then_some(0));
    let unsampled = sampled(&module, QUANTUM, |_| None);
    for (command, before) in [
        ("entries", VOLUME.as_bytes()),
        ("bodies", module.as_slice()),
    ] {
        for (case, profile) in [("too short", &short), ("no sample", &unsampled)] {
            let (input, count) = with_profile(before, profile);
            let args = [
                command,
                "--arch",
                name(host()),
                "--profile",
                &count,
                "--auto",
            ];
            let r = cherry(&args, &input);
            let bytes = answer(&r);
            assert!(
                !bytes.is_empty(),
                "{command}, {case}: a section, not no answer"
            );
            let s = Section::parse(bytes).expect("a section the reader takes");
            let t = Tables::parse(bytes).expect("its tables, as a runtime reads them");
            assert!(
                s.code.is_empty() && s.entries.is_empty() && s.sites.is_empty(),
                "{command}, {case}: {} bytes of code",
                s.code.len()
            );
            assert!(
                s.bodies.is_empty() && t.bodies.is_empty(),
                "{command}, {case}"
            );
            assert_eq!(
                (s.module, s.arch, t.code_len),
                (hash, host(), 0),
                "{command}, {case}"
            );
            // Without `--auto` the same input is compiled as ever.
            let plain = cherry(&args[..5], &input);
            let theirs = Section::parse(answer(&plain)).expect("a section");
            assert_eq!(theirs.bodies.len(), 3, "{command}, {case}");
            // And the report says why.
            let mut report = args.to_vec();
            report.push("--report");
            let said = cherry(&report, &input);
            assert_eq!((said.code, said.out.as_slice()), (Some(0), bytes));
            let last = said.err.lines().last().expect("a line");
            assert!(
                last.starts_with("auto saves ") && last.ends_with(": does not pay"),
                "{command}, {case}: {last}"
            );
        }
        let w = "the script's saving does not pay for the warm";
        let (input, count) = with_profile(before, &short);
        let args = [
            command,
            "--arch",
            name(host()),
            "--profile",
            &count,
            "--auto",
            "--report",
        ];
        let said = cherry(&args, &input);
        let line = said.err.lines().find(|l| l.starts_with("fn1 auto saves "));
        assert!(
            line.is_some_and(|l| l.ends_with(&format!(": left out, {w}"))),
            "{}",
            said.err
        );
        // A profile of another module is refused, with `--auto` as without.
        let other = Profile::new([9; 32], QUANTUM, 256, 4);
        let (input, count) = with_profile(before, &other);
        let args = [
            command,
            "--arch",
            name(host()),
            "--profile",
            &count,
            "--auto",
        ];
        refused(&cherry(&args, &input), 3, "of another module", command);
    }
    // A script the plan compiles nothing of says that, and not that
    // its code does not pay.
    let hello = kept(HELLO);
    let nothing = sampled(&hello, QUANTUM, |_| None);
    let (input, count) = with_profile(HELLO.as_bytes(), &nothing);
    let args = [
        "entries",
        "--arch",
        name(host()),
        "--profile",
        &count,
        "--auto",
        "--report",
    ];
    let said = cherry(&args, &input);
    assert_eq!(said.code, Some(0), "{}", said.err);
    let s = Section::parse(&said.out).expect("a section the reader takes");
    assert!(s.code.is_empty() && s.entries.is_empty() && s.bodies.is_empty());
    assert_eq!(
        said.err.lines().last(),
        Some("auto: the plan names nothing to compile: nothing is weighed"),
        "{}",
        said.err
    );
    // A script that does not parse is refused, not answered with nothing.
    let (input, count) = with_profile(b"roll = 1\n", &short);
    let args = [
        "entries",
        "--arch",
        name(host()),
        "--profile",
        &count,
        "--auto",
    ];
    refused(
        &cherry(&args, &input),
        3,
        "does not parse",
        "a script that does not parse",
    );
}

/// A profile's marks are read under `--auto` as without it: a function
/// whose builds keep losing gets no body and is not weighed, and what
/// is kept of a function a mark narrowed has the bytes it has without
/// `--auto`, with the same words in the report.
#[test]
fn auto_reads_a_profiles_marks_as_the_plan_does() {
    let module = kept(VOLUME);
    let hot = sampled(&module, QUANTUM, |_| Some(20));
    // Where `cold`'s body is entered, from the plan's own build.
    let (input, count) = with_profile(VOLUME.as_bytes(), &hot);
    let unmarked = entries(&input, host(), &["--profile", &count]);
    let unmarked = Section::parse(answer(&unmarked)).expect("a section");
    let cold = unmarked
        .bodies
        .iter()
        .find(|b| b.func == 2)
        .expect("`cold` has a body");
    let mut marked = hot.clone();
    for f in &mut marked.functions {
        match f.index {
            1 => f.left.push(profile::Left {
                pc: *cold.resumes.last().expect("a resume point"),
                count: 2,
            }),
            2 => {
                f.closed.push(*cold.resumes.last().expect("a resume point"));
                f.lost = 1;
            }
            3 => f.lost = profile::LOST_MOST,
            _ => {}
        }
    }
    assert!(marked.marked());
    let (input, count) = with_profile(VOLUME.as_bytes(), &marked);
    let plain = entries(&input, host(), &["--profile", &count, "--report"]);
    let auto = entries(&input, host(), &["--profile", &count, "--auto", "--report"]);
    assert_eq!(
        (plain.code, auto.code),
        (Some(0), Some(0)),
        "{}{}",
        plain.err,
        auto.err
    );
    let theirs = Section::parse(&plain.out).expect("a section");
    let ours = Section::parse(&auto.out).expect("a section");
    // Three lost builds: no body with `--auto` or without, and no
    // weighing of what the plan does not compile.
    assert!(theirs.bodies.iter().all(|b| b.func != 3));
    assert!(auto
        .err
        .contains("fn3 none: 3 builds of it lost, so it gets no body"));
    assert!(!auto.err.contains("fn3 auto "), "{}", auto.err);
    // What is kept is what the plan makes of the marked profile.
    assert!(!ours.bodies.is_empty());
    let kept: Vec<u32> = ours.bodies.iter().map(|b| b.func).collect();
    let same: Vec<_> = body_codes(&theirs)
        .into_iter()
        .filter(|(func, _, _)| kept.contains(func))
        .collect();
    assert_eq!(body_codes(&ours), same);
    // Each function's own line is the one it has without `--auto`.
    for func in &kept {
        let line = |text: &str| -> Option<String> {
            let start = format!("fn{func} body ");
            text.lines()
                .find(|l| l.starts_with(&start))
                .map(str::to_string)
        };
        assert!(line(&plain.err).is_some(), "{}", plain.err);
        assert_eq!(line(&auto.err), line(&plain.err), "fn{func}");
    }
    assert!(
        plain.err.contains("; "),
        "a mark took something: {}",
        plain.err
    );
}

/// A profile measured with a quantum of 0 (one `cig __feedback` wrote)
/// has no volume: `--auto` says so on standard error, with `--report`
/// and without, and answers a section with nothing in it. Without
/// `--auto` its sites are read as ever.
#[test]
fn auto_with_a_quantum_of_zero_says_so_and_compiles_nothing() {
    let module = kept(VOLUME);
    let hash = bc::module_hash(&module).expect("the module's hash");
    let zero = sampled(&module, 0, |_| Some(20));
    assert_eq!(zero.quantum, 0);
    let line = "auto: the profile was measured with a quantum of 0 and has no volume: nothing is compiled\n";
    for (command, before) in [
        ("entries", VOLUME.as_bytes()),
        ("bodies", module.as_slice()),
    ] {
        let (input, count) = with_profile(before, &zero);
        for more in [&["--auto"][..], &["--auto", "--report"]] {
            let mut args = vec![command, "--arch", name(host()), "--profile", count.as_str()];
            args.extend_from_slice(more);
            let r = cherry(&args, &input);
            assert_eq!(r.code, Some(0), "{command}: {}", r.err);
            assert_eq!(r.err, line, "{command} {more:?}");
            let s = Section::parse(&r.out).expect("a section the reader takes");
            assert!(s.code.is_empty() && s.entries.is_empty() && s.bodies.is_empty());
            assert_eq!(s.module, hash);
        }
        let plain = cherry(
            &[command, "--arch", name(host()), "--profile", &count],
            &input,
        );
        let s = Section::parse(answer(&plain)).expect("a section");
        assert_eq!(
            s.bodies.len(),
            3,
            "{command}: without `--auto` it compiles the plan's"
        );
    }
}

// ----- `--try`: a body no rule asked for (decision 0021) -----

/// `command` under `--auto` with `profile` after what it reads of `script`,
/// and `more` after that.
fn weighed(command: &str, script: &str, profile: &Profile, more: &[&str]) -> Ran {
    let module = kept(script);
    let before = match command {
        "entries" => script.as_bytes(),
        _ => module.as_slice(),
    };
    let (input, count) = with_profile(before, profile);
    let args = [
        command,
        "--arch",
        name(host()),
        "--profile",
        &count,
        "--auto",
    ];
    cherry(&[&args[..], more].concat(), &input)
}

/// The functions an answer has a typed entry for and those it has a body
/// for; none of either for an answer of no bytes.
fn compiled_in(ran: &Ran) -> (Vec<u32>, Vec<u32>) {
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    if ran.out.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let s = Section::parse(&ran.out).expect("a section");
    let mut entries: Vec<u32> = s.entries.iter().map(|e| e.func).collect();
    entries.dedup();
    (entries, s.bodies.iter().map(|b| b.func).collect())
}

/// `section` without the body of `func`: its code taken out, from its
/// offset to the next body's, and every body after it that much sooner.
/// What is left is a section again, in its own bytes.
fn without_body(section: &[u8], func: u32) -> Vec<u8> {
    let mut s = Section::parse(section).expect("a section");
    let at = s
        .bodies
        .iter()
        .position(|b| b.func == func)
        .expect("its body");
    let from = s.bodies[at].offset as usize;
    let to = s
        .bodies
        .get(at + 1)
        .map_or(s.code.len(), |b| b.offset as usize);
    s.code.drain(from..to);
    s.bodies.remove(at);
    for later in &mut s.bodies[at..] {
        later.offset -= (to - from) as u32;
    }
    s.to_bytes().expect("a section's bytes")
}

/// A profile of [`VOLUME`] in which `hot` and `both` pay and `cold` (fn2)
/// has no sample: the rule of volume leaves `cold` out.
fn cold_left_out() -> Profile {
    sampled(&kept(VOLUME), QUANTUM, |func| (func != 2).then_some(20))
}

/// `--try <I>` puts the body of function I into the answer whatever the
/// rule says, and the rest of the answer is what it is without it, byte
/// for byte: taken out again, the bytes are the answer's without `--try`.
/// On both commands.
#[test]
fn try_adds_one_functions_body_and_changes_no_other_byte() {
    let profile = cold_left_out();
    for command in ["entries", "bodies"] {
        let plain = weighed(command, VOLUME, &profile, &[]);
        assert_eq!(
            compiled_in(&plain).1,
            [1, 3],
            "{command}: `cold` is left out"
        );
        let tried = weighed(command, VOLUME, &profile, &["--try", "2"]);
        assert_eq!(compiled_in(&tried).1, [1, 2, 3], "{command}");
        assert_eq!(
            without_body(answer(&tried), 2),
            answer(&plain),
            "{command}: the rest of the answer, byte for byte"
        );
        // Each other body is the body it was, at its own resume points, and
        // the entries, the sites, the module and the rule are the same.
        let (ours, theirs) = (
            Section::parse(answer(&tried)).expect("a section"),
            Section::parse(answer(&plain)).expect("a section"),
        );
        let others: Vec<_> = body_codes(&ours)
            .into_iter()
            .filter(|(func, _, _)| *func != 2)
            .collect();
        assert_eq!(others, body_codes(&theirs), "{command}");
        assert_eq!(
            (&ours.entries, &ours.sites),
            (&theirs.entries, &theirs.sites)
        );
        assert_eq!((ours.module, ours.rule), (theirs.module, Rule::Loops));
        // It is a body a run can leave and come back to: it has a way in
        // beside its start.
        let body = ours.bodies.iter().find(|b| b.func == 2).expect("its body");
        assert!(body.resumes.len() > 1, "{command}: {:?}", body.resumes);
        // No typed entry is made for it.
        assert!(ours.entries.iter().all(|e| e.func != 2), "{command}");
        // The same answer every time, with the report and without, and the
        // report says which body it is.
        let again = weighed(command, VOLUME, &profile, &["--try", "2", "--report"]);
        assert_eq!(again.out, answer(&tried), "{command}");
        assert!(tried.err.is_empty(), "{command}: {}", tried.err);
        let line = again.err.lines().find(|l| l.starts_with("fn2 try: "));
        let line = line.unwrap_or_else(|| panic!("{command}: {}", again.err));
        assert!(
            line.starts_with("fn2 try: body ") && line.ends_with(", as the plan gives it"),
            "{command}: {line}"
        );
        // A function that is compiled already is not compiled twice: the
        // answer is the one without `--try`, and the report says so.
        let had = weighed(command, VOLUME, &profile, &["--try", "1", "--report"]);
        assert_eq!(had.out, answer(&plain), "{command}");
        assert!(
            had.err
                .contains("fn1 try: it is compiled without being asked for\n"),
            "{command}: {}",
            had.err
        );
    }
}

/// A function the plan has nothing for gets the body `--rule every` gives
/// it, and it is that body: the top level of [`VOLUME`] has no loop.
#[test]
fn try_gives_what_the_plan_has_nothing_for_the_body_every_gives() {
    let profile = cold_left_out();
    let module = kept(VOLUME);
    for command in ["entries", "bodies"] {
        let plain = weighed(command, VOLUME, &profile, &[]);
        let tried = weighed(command, VOLUME, &profile, &["--try", "0", "--report"]);
        assert_eq!(compiled_in(&tried).1, [0, 1, 3], "{command}");
        assert_eq!(without_body(&tried.out, 0), answer(&plain), "{command}");
        let line = tried.err.lines().find(|l| l.starts_with("fn0 try: "));
        let line = line.unwrap_or_else(|| panic!("{command}: {}", tried.err));
        assert!(
            line.starts_with("fn0 try: body ") && line.ends_with(", as `--rule every` gives it"),
            "{command}: {line}"
        );
        // The body's bytes are the ones `--rule every` makes from that
        // profile.
        let (input, count) = with_profile(&module, &profile);
        let every = cherry(
            &[
                "bodies",
                "--arch",
                name(host()),
                "--rule",
                "every",
                "--profile",
                &count,
            ],
            &input,
        );
        let of = |bytes: &[u8]| {
            let s = Section::parse(bytes).expect("a section");
            let top = body_codes(&s).into_iter().find(|(func, _, _)| *func == 0);
            let (_, resumes, code) = top.expect("the top level's body");
            // What follows a body to the next one's start is padding.
            let len = code
                .iter()
                .rposition(|byte| *byte != 0)
                .map_or(0, |at| at + 1);
            (resumes, code[..len].to_vec())
        };
        assert_eq!(of(&tried.out), of(answer(&every)), "{command}");
    }
}

/// An index the module has no function for is refused, as `--running`
/// refuses one, and `--try` is of `--auto`, takes one index, once.
#[test]
fn try_refuses_a_function_the_module_does_not_have() {
    let profile = cold_left_out();
    for command in ["entries", "bodies"] {
        for other in ["4", "5", "4294967295"] {
            let ran = weighed(command, VOLUME, &profile, &["--try", other]);
            let why = format!("`--try` names function {other}, and the module has 4");
            assert_eq!(ran.code, Some(3), "{command} {other}: {}", ran.err);
            assert!(ran.out.is_empty(), "{command} {other}");
            assert!(ran.err.contains(&why), "{command} {other}: {}", ran.err);
        }
        // The last function there is, is taken.
        let last = weighed(command, VOLUME, &profile, &["--try", "3"]);
        assert_eq!(last.code, Some(0), "{command}: {}", last.err);
        for (more, why) in [
            (
                &["--try"][..],
                "`--try` needs a value: a function by its index",
            ),
            (&["--try", "x"], "`--try x` is not a function by its index"),
            (
                &["--try", "1,2"],
                "`--try 1,2` is not a function by its index",
            ),
            (
                &["--try", "-1"],
                "`--try -1` is not a function by its index",
            ),
            (
                &["--try", "4294967296"],
                "`--try 4294967296` is not a function by its index",
            ),
            (&["--try", "1", "--try", "2"], "`--try` is given twice"),
        ] {
            let ran = weighed(command, VOLUME, &profile, more);
            assert_eq!(ran.code, Some(2), "{command} {more:?}: {}", ran.err);
            assert!(ran.out.is_empty(), "{command} {more:?}");
            assert!(ran.err.contains(why), "{command} {more:?}: {}", ran.err);
        }
        // Without `--auto` it is a usage error.
        let (input, count) = with_profile(VOLUME.as_bytes(), &profile);
        let args = [
            "entries",
            "--arch",
            name(host()),
            "--profile",
            &count,
            "--try",
            "2",
        ];
        let ran = cherry(&args, &input);
        assert_eq!(ran.code, Some(2), "{}", ran.err);
        assert!(ran.err.contains("`--try` needs `--auto`"), "{}", ran.err);
    }
}

/// [`cold_left_out`], with a record for `func` that says how its trial
/// stands.
fn tried_as(func: u32, tried: profile::Tried) -> Profile {
    let mut profile = cold_left_out();
    let at = profile.functions.partition_point(|f| f.index < func);
    match profile.functions.get_mut(at).filter(|f| f.index == func) {
        Some(record) => record.tried = tried,
        None => {
            let record = profile::Function {
                tried,
                ..profile::Function::new(func, profile::Bucket::Samples(2))
            };
            profile.functions.insert(at, record);
        }
    }
    profile
}

/// A function whose record says a trial found its machine code faster is
/// compiled where the rule of volume says no, and every other stage of a
/// trial is not read: the answer is the one for a function never tried.
#[test]
fn a_function_a_trial_found_faster_is_compiled_whatever_the_rule_says() {
    use profile::Tried;
    for command in ["entries", "bodies"] {
        let never = weighed(command, VOLUME, &cold_left_out(), &[]);
        assert_eq!(compiled_in(&never).1, [1, 3], "{command}");
        let yes = weighed(command, VOLUME, &tried_as(2, Tried::Yes), &["--report"]);
        assert_eq!(compiled_in(&yes).1, [1, 2, 3], "{command}: {}", yes.err);
        assert_eq!(without_body(&yes.out, 2), answer(&never), "{command}");
        assert!(
            yes.err.contains("fn2 auto saves ") && yes.err.contains(": compiled\n"),
            "{command}: {}",
            yes.err
        );
        // (With a record it's a function that ran, and nobody knows how often its loop turned
        // between two samples. The rule may say yes to that. So the others are held to the same
        // record with no trial in it, and the top level, which has no loop, to its bytecode.)
        let not_yet = weighed(command, VOLUME, &tried_as(2, Tried::Never), &[]);
        for other in [
            Tried::Unanswered(1),
            Tried::Unanswered(2),
            Tried::Unanswered(3),
            Tried::No,
        ] {
            let ran = weighed(command, VOLUME, &tried_as(2, other), &[]);
            assert_eq!(answer(&ran), answer(&not_yet), "{command} {other:?}");
            let top = weighed(command, VOLUME, &tried_as(0, other), &[]);
            assert_eq!(compiled_in(&top).1, [1, 3], "{command} {other:?}");
        }
        // One the plan has nothing for gets the body `--rule every` gives:
        // the top level, which has no loop.
        let top = weighed(command, VOLUME, &tried_as(0, Tried::Yes), &[]);
        assert_eq!(compiled_in(&top).1, [0, 1, 3], "{command}");
        assert_eq!(without_body(answer(&top), 0), answer(&never), "{command}");
        // And where nothing else pays, the answer is that function alone.
        let module = kept(VOLUME);
        let mut cold = sampled(&module, QUANTUM, |_| None);
        cold.functions.push(profile::Function {
            tried: Tried::Yes,
            ..profile::Function::new(2, profile::Bucket::Samples(2))
        });
        let alone = weighed(command, VOLUME, &cold, &[]);
        assert_eq!(compiled_in(&alone), (vec![], vec![2]), "{command}");
        cold.functions[0].tried = Tried::No;
        let none = weighed(command, VOLUME, &cold, &[]);
        assert_eq!(compiled_in(&none), (vec![], vec![]), "{command}");
    }
}

/// A function with a typed entry that the rule of volume leaves out has
/// its entry back when a trial found it faster: typed entries included.
#[test]
fn a_function_a_trial_found_faster_keeps_its_typed_entry() {
    use profile::Tried;
    let module = kept(ONE_CALL);
    // No sample in the loop: by the profile its typed entry saves nothing.
    let little = sampled(&module, QUANTUM, |_| None);
    let plain = weighed("entries", ONE_CALL, &little, &["--report"]);
    assert_eq!(compiled_in(&plain), (vec![], vec![]), "{}", plain.err);
    let mut faster = little.clone();
    faster.functions.push(profile::Function {
        tried: Tried::Yes,
        ..profile::Function::new(1, profile::Bucket::Samples(2))
    });
    let yes = weighed("entries", ONE_CALL, &faster, &["--report"]);
    assert_eq!(compiled_in(&yes), (vec![1], vec![]), "{}", yes.err);
    // And `--try` gives it a body and no entry: a run can leave a body.
    let tried = weighed("entries", ONE_CALL, &little, &["--try", "1"]);
    assert_eq!(compiled_in(&tried), (vec![], vec![1]), "{}", tried.err);
}

/// `--model` is for tests and the help does not name it: `none` has the
/// rule say that nothing pays, but what `--try` or a trial's answer
/// names, and `all` that everything pays, with the body `--rule every`
/// gives for a function the plan has nothing for.
#[test]
fn a_model_that_is_wrong_on_purpose_keeps_nothing_or_everything() {
    use profile::Tried;
    let module = kept(VOLUME);
    let all = sampled(&module, QUANTUM, |_| Some(20));
    for command in ["entries", "bodies"] {
        let counted = weighed(command, VOLUME, &all, &[]);
        assert_eq!(
            compiled_in(&counted).1,
            [1, 2, 3],
            "{command}: all of them pay"
        );
        // Nothing pays: a section with no code, which names the module.
        let none = weighed(command, VOLUME, &all, &["--model", "none", "--report"]);
        assert_eq!(
            compiled_in(&none),
            (vec![], vec![]),
            "{command}: {}",
            none.err
        );
        assert!(!none.out.is_empty(), "{command}: an answer all the same");
        assert!(
            none.err
                .contains("auto: told that nothing pays (`--model none`)\n"),
            "{command}: {}",
            none.err
        );
        // But the function to try, and one a trial found faster.
        let tried = weighed(command, VOLUME, &all, &["--model", "none", "--try", "3"]);
        assert_eq!(compiled_in(&tried), (vec![], vec![3]), "{command}");
        let mut faster = all.clone();
        faster.functions[0].tried = Tried::Yes;
        assert_eq!(faster.functions[0].index, 1);
        let yes = weighed(command, VOLUME, &faster, &["--model", "none"]);
        assert_eq!(compiled_in(&yes), (vec![], vec![1]), "{command}");
        let both = weighed(command, VOLUME, &faster, &["--model", "none", "--try", "3"]);
        assert_eq!(compiled_in(&both), (vec![], vec![1, 3]), "{command}");
        // Everything pays: what the rule would leave out, and the top
        // level, which the plan gives nothing.
        let every = weighed(
            command,
            VOLUME,
            &cold_left_out(),
            &["--model", "all", "--report"],
        );
        assert_eq!(
            compiled_in(&every).1,
            [0, 1, 2, 3],
            "{command}: {}",
            every.err
        );
        assert!(
            every
                .err
                .contains("auto: told that everything pays (`--model all`)\n"),
            "{command}: {}",
            every.err
        );
        // It is of `--auto`, and takes one of two names.
        let ran = weighed(command, VOLUME, &all, &["--model", "some"]);
        assert_eq!(ran.code, Some(2), "{command}: {}", ran.err);
        assert!(
            ran.err.contains("`--model some` is not one of none|all"),
            "{command}: {}",
            ran.err
        );
        let (input, count) = with_profile(module.as_slice(), &all);
        let args = [
            "bodies",
            "--arch",
            name(host()),
            "--profile",
            &count,
            "--model",
            "all",
        ];
        let ran = cherry(&args, &input);
        assert_eq!(ran.code, Some(2), "{}", ran.err);
        assert!(ran.err.contains("`--model` needs `--auto`"), "{}", ran.err);
    }
    let help = cherry(&["--help"], b"");
    let said = String::from_utf8_lossy(&help.out).to_string();
    assert!(said.contains("--try <I>"), "{said}");
    assert!(!said.contains("--model"), "the help names it: {said}");
}
