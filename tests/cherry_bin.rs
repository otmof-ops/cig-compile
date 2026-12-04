// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `cig-cherry` as it is built: a bytecode module on standard input, a
//! stage c section of bodies on standard output, and the versions answer
//! `cig cherry warm` reads before it sends a module.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use cig_native::{Arch, Rule, Section, Tables};
use cigscript::cig_bytecode as bc;
use wait_timeout::ChildExt;

const CHERRY: &str = env!("CARGO_BIN_EXE_cig-cherry");

/// Where `cigcompile build --stage c` makes native code.
const NATIVE: bool = cfg!(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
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

/// What the generator gives for `module`, joined into a section that
/// holds nothing else: `None` when no function gets a body.
fn joined(module: &[u8], rule: Rule, arch: Arch) -> Option<Vec<u8>> {
    let parsed = bc::parse_module(module).expect("a module");
    let made = cig_codegen::bodies(&parsed, rule, arch).expect("the generator");
    if made.bodies.is_empty() {
        return None;
    }
    let mut section = Section {
        arch,
        module: bc::module_hash(module).unwrap(),
        code: Vec::new(),
        entries: Vec::new(),
        sites: Vec::new(),
        bodies: Vec::new(),
        rule: Rule::None,
    };
    made.join(&mut section).expect("the bodies join");
    Some(section.to_bytes().expect("a section"))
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

/// The versions answer: nine names, once each, in the order the
/// interface gives, each with the constant this test was built with.
#[test]
fn versions_are_this_builds_constants() {
    let r = cherry(&["--versions"], b"");
    let said = String::from_utf8(answer(&r).to_vec()).expect("text");
    let generator = format!(
        "cigcompile-{}+cig-codegen-{}+cranelift-{}",
        env!("CARGO_PKG_VERSION"),
        locked("cig-codegen"),
        locked("cranelift-codegen")
    );
    assert!(!generator.contains(char::is_whitespace), "{generator:?}");
    let want = [
        ("cig-cherry", env!("CARGO_PKG_VERSION").to_string()),
        ("cigscript", cigscript::VERSION.to_string()),
        ("lowering", cigscript::lower::VERSION.to_string()),
        ("level", cigscript::lower::DEFAULT_LEVEL.to_string()),
        ("bytecode", bc::FORMAT_VERSION.to_string()),
        ("section", cig_native::VERSION.to_string()),
        ("interface", cig_native::INTERFACE.to_string()),
        ("generator", generator),
        ("arch", "x86-64 aarch64".to_string()),
    ];
    let want: String = want.iter().map(|(n, v)| format!("{n} {v}\n")).collect();
    assert_eq!(said, want);
    // Every machine it names is one `bodies` takes, and this machine is
    // among them where a section has a code for it.
    let arch = said.lines().last().unwrap().strip_prefix("arch ").unwrap();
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
                Some(bytes) => {
                    assert!(bytes.parse::<u32>().unwrap() > 0, "{line:?}");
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
    let mut f = std::fs::File::open(at.join(script)).unwrap();
    let program = cigscript::program::read(&mut f)
        .expect("the program reads")
        .expect("a program");
    assert_eq!(program.stage(), cigscript::program::Stage::C, "{script}");
    (
        program.bytecode(&mut f).expect("its module"),
        program.body(&mut f, "native").expect("its native code"),
    )
}

/// The bodies are the compiled program's bodies: for five scripts, each
/// body in the answer is, byte for byte, that function's body in the
/// section `cigcompile build --stage c` makes of the same module.
#[test]
fn bodies_of_a_module_are_the_stage_c_bodies_byte_for_byte() {
    if !NATIVE {
        println!("skipped: `cigcompile build --stage c` makes native code on Linux x86-64 and aarch64 only");
        return;
    }
    let scripts = [
        ("loop", include_str!("../bench/loop.cig")),
        ("mandel", include_str!("../bench/mandel.cig")),
        ("fannkuch", include_str!("../bench/fannkuch.cig")),
        ("nbody", include_str!("../bench/nbody.cig")),
        ("lists", include_str!("../bench/lists.cig")),
    ];
    for (script, source) in scripts {
        let (module, native) = built(script, source);
        let theirs = Section::parse(&native).expect("the program's section");
        assert_eq!(Some(theirs.module), bc::module_hash(&module), "{script}");
        assert_eq!(theirs.rule, Rule::Loops, "{script}");
        assert!(!theirs.bodies.is_empty(), "{script}: a program with a body");
        let r = bodies(&module, host(), &[]);
        let ours = Section::parse(answer(&r)).expect("a section");
        assert_eq!(ours.module, theirs.module, "{script}");
        assert_eq!(body_codes(&ours), body_codes(&theirs), "{script}");
        assert_eq!(
            Some(answer(&r)),
            joined(&module, Rule::Loops, host()).as_deref(),
            "{script}"
        );
    }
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

/// It opens no file of its own. Every path a `bodies` run opens is one
/// the process opens before any of this executable's code runs: the
/// loader's (its cache and the shared libraries), and, in a build
/// against glibc, the standard library's one reading of
/// `/proc/self/maps` for the main thread's stack. A run that only
/// prints the versions opens the same paths, in the same order.
#[cfg(target_os = "linux")]
#[test]
fn it_opens_no_file_of_its_own() {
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
    let Some((versions, starting)) = opened(&["--versions"], b"") else {
        return;
    };
    assert_eq!(versions.code, Some(0), "{}", versions.err);
    assert_eq!(paths, starting, "compiling opens what starting opens");
}

/// A reader that has gone is a quiet exit: no line, and not the status
/// of an answer that was given.
#[cfg(unix)]
#[test]
fn a_closed_standard_output_is_a_quiet_exit() {
    let module = module_of(LOOPS);
    let mut child = command(&["bodies", "--arch", name(host())])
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
