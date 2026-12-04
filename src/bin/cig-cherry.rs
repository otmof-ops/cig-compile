// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `cig-cherry`: the hot code of a CigScript script, compiled.
//!
//! `cig cherry warm` starts it. `cig` links no code generator, so the
//! compiling is done here, by `cig-codegen`. It has two commands:
//!
//! - `bodies`: a bytecode module's bytes on standard input, a stage c
//!   section of its bodies on standard output.
//! - `entries`: a script's text on standard input, and on standard
//!   output the section a stage c program carries for that text: its
//!   typed entries, their sites, and its bodies. The text is lowered as
//!   `cig run` lowers it (parsed, checked with no extra name, lowered
//!   under the file name `""` at the default level), so the section's
//!   footer names the module `cig` keeps for the script.
//!
//! Either answers with nothing when there is nothing to compile.
//!
//! ```text
//! cig-cherry --versions
//! cig-cherry bodies --arch <x86-64|aarch64> [--rule <loops|every>] [--report]
//! cig-cherry entries --arch <x86-64|aarch64> [--rule <loops|every>] [--report]
//! ```
//!
//! The answer is a function of standard input and the arguments alone:
//! no file is opened, and no environment variable and no clock is read.
//! Nothing is written to standard output before the whole answer
//! exists.
//!
//! Exit status: 0 done; 2 usage; 3 the input was not accepted (a module
//! that does not parse, whose hash does not match, of another format
//! version, or that does not verify; a script that is not UTF-8, does
//! not parse, does not check, or that the lowering declines); 4 the
//! generator failed on it, or the lowering did; 1 standard input or
//! standard output failed.

use std::io::{Read, Write};
use std::process::ExitCode;

use cig_native::{Arch, Rule};
use cigscript::cig_bytecode as bc;

/// Standard input or standard output failed.
const IO: u8 = 1;
/// The command line is not the interface's.
const USAGE: u8 = 2;
/// The module, or the script, was not accepted.
const REFUSED: u8 = 3;
/// The generator failed on what it was given: a defect.
const DEFECT: u8 = 4;

/// The machines it compiles for, by the names `--arch` takes.
const ARCHES: [(&str, Arch); 2] = [("x86-64", Arch::X86_64), ("aarch64", Arch::Aarch64)];
/// The rules `--rule` takes: the plan, and a body for every function.
const RULES: [(&str, Rule); 2] = [("loops", Rule::Loops), ("every", Rule::Every)];

const HELP: &str = "\
cig-cherry compiles the hot code of a CigScript script to machine code.
`bodies`: a bytecode module on standard input, a stage c section of its bodies
on standard output. `entries`: a script's text on standard input, the section a
stage c program carries for it on standard output: typed entries and bodies.
`cig cherry warm` starts it; it is not a command to run by hand.

usage: cig-cherry --versions
       cig-cherry bodies --arch <x86-64|aarch64> [--rule <loops|every>] [--report]
       cig-cherry entries --arch <x86-64|aarch64> [--rule <loops|every>] [--report]
";

/// What a command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Help,
    Versions,
    Bodies {
        arch: Arch,
        rule: Rule,
        report: bool,
    },
    Entries {
        arch: Arch,
        rule: Rule,
        report: bool,
    },
}

fn main() -> ExitCode {
    // One line for a panic, and no reading of the environment for how
    // to print it.
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let what = info.payload_as_str().unwrap_or("no message");
        say(&format!("a panic{at}: {what}"));
    }));
    let args: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect();
    let ask = match args {
        Ok(args) => parse(&args),
        Err(_) => Err("an argument is not UTF-8".to_string()),
    };
    match ask {
        Ok(Ask::Help) => answer(HELP.as_bytes()),
        Ok(Ask::Versions) => answer(versions().as_bytes()),
        Ok(Ask::Bodies { arch, rule, report }) => bodies(arch, rule, report),
        Ok(Ask::Entries { arch, rule, report }) => entries(arch, rule, report),
        Err(what) => fail(USAGE, &format!("{what} (see `cig-cherry --help`)")),
    }
}

/// The command line, read: every argument is one the interface names.
fn parse(args: &[String]) -> Result<Ask, String> {
    let mut rest = args.iter().map(String::as_str);
    let command = match rest.next() {
        None => return Err("no command: `--versions`, `bodies` or `entries`".to_string()),
        Some("--help" | "-h") => return Ok(Ask::Help),
        Some("--versions") => {
            return match rest.next() {
                None => Ok(Ask::Versions),
                Some(more) => Err(format!(
                    "`--versions` takes nothing, and `{more}` follows it"
                )),
            }
        }
        Some(command @ ("bodies" | "entries")) => command,
        Some(other) => {
            return Err(format!(
                "`{other}` is not a command: `--versions`, `bodies` or `entries`"
            ))
        }
    };
    let (mut arch, mut rule, mut report) = (None, None, false);
    while let Some(arg) = rest.next() {
        match arg {
            "--arch" => set(&mut arch, "--arch", rest.next(), &ARCHES)?,
            "--rule" => set(&mut rule, "--rule", rest.next(), &RULES)?,
            "--report" => report = true,
            other => return Err(format!("`{command}` takes no `{other}`")),
        }
    }
    let arch = arch.ok_or_else(|| format!("`{command}` needs `--arch <x86-64|aarch64>`"))?;
    let rule = rule.unwrap_or(Rule::Loops);
    Ok(match command {
        "entries" => Ask::Entries { arch, rule, report },
        _ => Ask::Bodies { arch, rule, report },
    })
}

/// One option's value, by its name in `known`; given once.
fn set<T: Copy>(
    slot: &mut Option<T>,
    option: &str,
    value: Option<&str>,
    known: &[(&str, T)],
) -> Result<(), String> {
    let names = || known.iter().map(|(n, _)| *n).collect::<Vec<_>>().join("|");
    let value = value.ok_or_else(|| format!("`{option}` needs a value: {}", names()))?;
    let found = known.iter().find(|(n, _)| *n == value);
    let (_, found) =
        found.ok_or_else(|| format!("`{option} {value}` is not one of {}", names()))?;
    match slot.replace(*found) {
        None => Ok(()),
        Some(_) => Err(format!("`{option}` is given twice")),
    }
}

/// The versions answer: what this executable was built from, a name and
/// a value a line.
fn versions() -> String {
    let arches: Vec<&str> = ARCHES.iter().map(|(n, _)| *n).collect();
    let lines: [(&str, String); 9] = [
        ("cig-cherry", env!("CARGO_PKG_VERSION").to_string()),
        ("cigscript", cigscript::VERSION.to_string()),
        ("lowering", cigscript::lower::VERSION.to_string()),
        ("level", cigscript::lower::DEFAULT_LEVEL.to_string()),
        ("bytecode", bc::FORMAT_VERSION.to_string()),
        ("section", cig_native::VERSION.to_string()),
        ("interface", cig_native::INTERFACE.to_string()),
        // This package's version comes first: it moves with every
        // release, and so with every change to what the plan picks.
        (
            "generator",
            format!(
                "cigcompile-{}+{}",
                env!("CARGO_PKG_VERSION"),
                cig_codegen::generator()
            ),
        ),
        ("arch", arches.join(" ")),
    ];
    lines.iter().map(|(n, v)| format!("{n} {v}\n")).collect()
}

/// `bodies`: the module on standard input, parsed and verified, then
/// its bodies as a section.
fn bodies(arch: Arch, rule: Rule, report: bool) -> ExitCode {
    let mut bytes = Vec::new();
    if let Err(e) = std::io::stdin().lock().read_to_end(&mut bytes) {
        return fail(IO, &format!("standard input could not be read: {e}"));
    }
    if bytes.is_empty() {
        return fail(
            REFUSED,
            "standard input is empty: a bytecode module goes there",
        );
    }
    // The parser checks the header, the version and the hash over every
    // byte after it; the verifier, everything the generator's reading of
    // a function's control flow relies on.
    let module = match bc::parse_module(&bytes) {
        Ok(m) => m,
        Err(e) => return fail(REFUSED, &format!("standard input is not a module: {e}")),
    };
    let Some(hash) = bc::module_hash(&bytes) else {
        return fail(REFUSED, "standard input is not a module: it has no header");
    };
    let verified = match bc::verify_module(&module) {
        Ok(v) => v,
        Err(e) => return fail(REFUSED, &format!("the module does not verify: {e}")),
    };
    let made = match guarded(|| cig_codegen::body_section(&verified, hash, rule, arch)) {
        Ok(made) => made,
        Err(Failed::Said(e)) => return fail(DEFECT, &format!("the code generator failed: {e}")),
        // The hook has said where.
        Err(Failed::Panicked) => return ExitCode::from(DEFECT),
    };
    if report {
        let _ = std::io::stderr().lock().write_all(told(&made).as_bytes());
    }
    answer(&made.bytes)
}

/// `entries`: the script's text on standard input, lowered as `cig run`
/// lowers it, then the section a stage c program carries for it.
fn entries(arch: Arch, rule: Rule, report: bool) -> ExitCode {
    let mut bytes = Vec::new();
    if let Err(e) = std::io::stdin().lock().read_to_end(&mut bytes) {
        return fail(IO, &format!("standard input could not be read: {e}"));
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(e) => return fail(REFUSED, &format!("standard input is not UTF-8: {e}")),
    };
    // What `cig run` does before it keeps a module: the parse, the check
    // with no extra name, and the lowering under the file name `""` at
    // the default level. The name is in the module, and so in its hash.
    let program = match cigscript::syntax::parse(text) {
        Ok(p) => p,
        Err(d) => {
            let what = placed(d.span, &d.message);
            return fail(REFUSED, &format!("the script does not parse: {what}"));
        }
    };
    let errors = cigscript::check::check(&program, &[]).errors;
    if let Some(d) = errors.first() {
        let what = placed(d.span, &d.message);
        return fail(REFUSED, &format!("the script does not check: {what}"));
    }
    let level = cigscript::lower::DEFAULT_LEVEL;
    let lowered = match cigscript::lower::lowered_with_cir(&program, "", level) {
        Ok(l) => l,
        // The lowering's own defect is not the script's.
        Err(stop) if stop.bug => {
            let what = placed(stop.span, &stop.what);
            return fail(DEFECT, &format!("the lowering failed: {what}"));
        }
        Err(stop) => {
            let what = placed(stop.span, &stop.what);
            return fail(REFUSED, &format!("the script is not lowered: {what}"));
        }
    };
    let mode = cig_codegen::Mode::Promoted;
    let made = match guarded(|| cig_codegen::script_section(&lowered, arch, rule, mode)) {
        Ok(made) => made,
        Err(Failed::Said(e)) => return fail(DEFECT, &format!("the code generator failed: {e}")),
        // The hook has said where.
        Err(Failed::Panicked) => return ExitCode::from(DEFECT),
    };
    // Nothing compiled is no section, as for a compiled program.
    let section = match made.section.entries.is_empty() && made.section.bodies.is_empty() {
        true => Vec::new(),
        false => match made.section.to_bytes() {
            Ok(bytes) => bytes,
            Err(e) => {
                return fail(
                    DEFECT,
                    &format!("the code generator failed: the section's writer refused: {e}"),
                )
            }
        },
    };
    if report {
        let _ = std::io::stderr()
            .lock()
            .write_all(told_script(&made).as_bytes());
    }
    answer(&section)
}

/// `what` with its place in the script before it, when it has one.
fn placed(span: Option<cigscript::syntax::span::Span>, what: &str) -> String {
    match span {
        Some(s) => format!("{}:{}: {what}", s.line, s.col),
        None => what.to_string(),
    }
}

/// How the generator failed: with an error it returned, or with a panic
/// under it (Cranelift's).
#[derive(Debug)]
enum Failed {
    Said(cig_codegen::Error),
    Panicked,
}

/// The generator's call, with a panic under it caught.
fn guarded<T>(generate: impl FnOnce() -> Result<T, cig_codegen::Error>) -> Result<T, Failed> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(generate))
        .map_err(|_| Failed::Panicked)?
        .map_err(Failed::Said)
}

/// The report: a line a function, then the totals.
fn told(made: &cig_codegen::BodySection) -> String {
    let mut text = String::new();
    let (mut with_body, mut code) = (0usize, 0u64);
    for o in &made.report {
        match o.compiled {
            true => {
                with_body += 1;
                code += u64::from(o.code_bytes);
                text.push_str(&format!("fn{} body {}\n", o.func, o.code_bytes));
            }
            false => text.push_str(&format!("fn{} none: {}\n", o.func, line(&o.why))),
        }
    }
    text.push_str(&format!(
        "total bodies {with_body} functions {} bytes {code}\n",
        made.report.len()
    ));
    text
}

/// The report of `entries`, in the module's function order: a line for
/// each typed entry of a function, a line for its body, and for a
/// function with neither a line that says why; then the totals.
fn told_script(made: &cig_codegen::ScriptSection) -> String {
    let section = &made.section;
    // A type by its name: `int`, `float`, `dynamic`.
    fn named(t: impl std::fmt::Debug) -> String {
        format!("{t:?}").to_lowercase()
    }
    fn row<T: std::fmt::Debug>(types: &[T]) -> String {
        let names: Vec<String> = types.iter().map(named).collect();
        format!("({})", names.join(", "))
    }
    let mut text = String::new();
    for o in &made.bodies {
        let mut any = false;
        for e in section.entries.iter().filter(|e| e.func == o.func) {
            any = true;
            let (args, ret) = (row(&e.args), named(e.ret));
            text.push_str(&format!("fn{} entry {args} -> {ret}\n", o.func));
        }
        if o.compiled {
            any = true;
            text.push_str(&format!("fn{} body {}\n", o.func, o.code_bytes));
        }
        if any {
            continue;
        }
        // Why it has no body, and why each row of argument types it is
        // called with has no entry. The top level is called with none.
        let mut why = line(&o.why);
        let rows = made
            .entries
            .iter()
            .filter(|s| !s.compiled && o.func != 0 && made.index.get(&s.func) == Some(&o.func));
        for s in rows {
            why.push_str(&format!(
                "; no entry for {}: {}",
                row(&s.row.0),
                line(&s.why)
            ));
        }
        text.push_str(&format!("fn{} none: {why}\n", o.func));
    }
    text.push_str(&format!(
        "total entries {} bodies {} functions {} bytes {}\n",
        section.entries.len(),
        section.bodies.len(),
        made.bodies.len(),
        section.code.len()
    ));
    text
}

/// The whole answer in one write, then a flush. A reader that has gone
/// is a quiet exit.
fn answer(bytes: &[u8]) -> ExitCode {
    let mut out = std::io::stdout().lock();
    match out.write_all(bytes).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::from(IO),
        Err(e) => fail(IO, &format!("standard output could not be written: {e}")),
    }
}

/// `what` as one line: a message of several (Cranelift's verifier
/// writes them) with its breaks as spaces.
fn line(what: &str) -> String {
    what.split(|c: char| c.is_control())
        .filter(|part| !part.trim().is_empty())
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

/// One line on standard error.
fn say(what: &str) {
    let _ = std::io::stderr()
        .lock()
        .write_all(format!("cig-cherry: {}\n", line(what)).as_bytes());
}

fn fail(code: u8, what: &str) -> ExitCode {
    say(what);
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(args: &[&str]) -> Result<Ask, String> {
        parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_command_line_is_read_as_the_interface_gives_it() {
        assert_eq!(asked(&["--versions"]), Ok(Ask::Versions));
        assert_eq!(asked(&["--help"]), Ok(Ask::Help));
        assert_eq!(
            asked(&["bodies", "--arch", "aarch64"]),
            Ok(Ask::Bodies {
                arch: Arch::Aarch64,
                rule: Rule::Loops,
                report: false
            })
        );
        assert_eq!(
            asked(&["bodies", "--report", "--rule", "every", "--arch", "x86-64"]),
            Ok(Ask::Bodies {
                arch: Arch::X86_64,
                rule: Rule::Every,
                report: true
            })
        );
        for refused in [
            &[][..],
            &["bodies"],
            &["bodies", "--arch", "x86_64"],
            &["bodies", "--arch", "x86-64", "--rule", "none"],
            &["bodies", "--arch=x86-64"],
            &["--versions", "--report"],
        ] {
            assert!(asked(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn entries_takes_what_bodies_takes() {
        assert_eq!(
            asked(&["entries", "--arch", "x86-64"]),
            Ok(Ask::Entries {
                arch: Arch::X86_64,
                rule: Rule::Loops,
                report: false
            })
        );
        assert_eq!(
            asked(&["entries", "--rule", "every", "--report", "--arch", "aarch64"]),
            Ok(Ask::Entries {
                arch: Arch::Aarch64,
                rule: Rule::Every,
                report: true
            })
        );
        for refused in [
            &["entries"][..],
            &["entries", "--arch", "x86_64"],
            &["entries", "--arch", "x86-64", "script.cig"],
            &["entries", "bodies", "--arch", "x86-64"],
            &["--entries"],
        ] {
            let why = asked(refused).expect_err("refused");
            assert!(!why.is_empty(), "{refused:?}");
        }
        // Each command names itself in what it refuses.
        let of = |command: &str| asked(&[command, "--quiet"]).unwrap_err();
        assert_eq!(of("bodies"), "`bodies` takes no `--quiet`");
        assert_eq!(of("entries"), "`entries` takes no `--quiet`");
        assert_eq!(
            asked(&["bodies"]).unwrap_err(),
            "`bodies` needs `--arch <x86-64|aarch64>`"
        );
    }

    /// A message with a place is said with its line and column first.
    #[test]
    fn a_place_in_the_script_comes_first() {
        let at = cigscript::syntax::span::Span::new(4, 9, 2, 3);
        assert_eq!(placed(Some(at), "what"), "2:3: what");
        assert_eq!(placed(None, "what"), "what");
    }

    /// The generator's own error and a panic under it are both the
    /// generator's failure (status 4), told apart for the line.
    #[test]
    fn a_generator_that_fails_or_panics_is_caught() {
        assert!(matches!(guarded(|| Ok(7)), Ok(7)));
        let said = guarded::<()>(|| {
            Err(cig_codegen::Error::BodyTooMany {
                what: "bodies",
                count: 1,
            })
        });
        assert!(matches!(said, Err(Failed::Said(_))), "{said:?}");
        let panicked = guarded::<()>(|| panic!("a defect"));
        assert!(matches!(panicked, Err(Failed::Panicked)), "{panicked:?}");
    }

    #[test]
    fn a_message_of_several_lines_is_said_in_one() {
        assert_eq!(line("one\n  two\r\n\tthree\n"), "one two three");
        assert_eq!(line("as it is"), "as it is");
    }
}
