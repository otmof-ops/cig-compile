// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `cig-cherry`: the hot code of a CigScript bytecode module, compiled.
//!
//! `cig cherry warm` starts it. `cig` links no code generator, so the
//! compiling is done here, by `cig-codegen`: a module's bytes on
//! standard input, a stage c section of its bodies on standard output.
//!
//! ```text
//! cig-cherry --versions
//! cig-cherry bodies --arch <x86-64|aarch64> [--rule <loops|every>] [--report]
//! ```
//!
//! The answer is a function of standard input and the arguments alone:
//! no file is opened, and no environment variable and no clock is read.
//! Nothing is written to standard output before the whole answer
//! exists.
//!
//! Exit status: 0 done; 2 usage; 3 the module was not accepted (it does
//! not parse, its hash does not match, it is another format version, or
//! it does not verify); 4 the generator failed on it; 1 standard input
//! or standard output failed.

use std::io::{Read, Write};
use std::process::ExitCode;

use cig_native::{Arch, Rule};
use cigscript::cig_bytecode as bc;

/// Standard input or standard output failed.
const IO: u8 = 1;
/// The command line is not the interface's.
const USAGE: u8 = 2;
/// The module was not accepted.
const REFUSED: u8 = 3;
/// The generator failed on a module it was given: a defect.
const DEFECT: u8 = 4;

/// The machines it compiles for, by the names `--arch` takes.
const ARCHES: [(&str, Arch); 2] = [("x86-64", Arch::X86_64), ("aarch64", Arch::Aarch64)];
/// The rules `--rule` takes: the plan, and a body for every function.
const RULES: [(&str, Rule); 2] = [("loops", Rule::Loops), ("every", Rule::Every)];

const HELP: &str = "\
cig-cherry compiles the hot code of a CigScript bytecode module to machine code:
a module on standard input, a stage c section of its bodies on standard output.
`cig cherry warm` starts it; it is not a command to run by hand.

usage: cig-cherry --versions
       cig-cherry bodies --arch <x86-64|aarch64> [--rule <loops|every>] [--report]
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
        Err(what) => fail(USAGE, &format!("{what} (see `cig-cherry --help`)")),
    }
}

/// The command line, read: every argument is one the interface names.
fn parse(args: &[String]) -> Result<Ask, String> {
    let mut rest = args.iter().map(String::as_str);
    match rest.next() {
        None => return Err("no command: `--versions` or `bodies`".to_string()),
        Some("--help" | "-h") => return Ok(Ask::Help),
        Some("--versions") => {
            return match rest.next() {
                None => Ok(Ask::Versions),
                Some(more) => Err(format!(
                    "`--versions` takes nothing, and `{more}` follows it"
                )),
            }
        }
        Some("bodies") => {}
        Some(other) => {
            return Err(format!(
                "`{other}` is not a command: `--versions` or `bodies`"
            ))
        }
    }
    let (mut arch, mut rule, mut report) = (None, None, false);
    while let Some(arg) = rest.next() {
        match arg {
            "--arch" => set(&mut arch, "--arch", rest.next(), &ARCHES)?,
            "--rule" => set(&mut rule, "--rule", rest.next(), &RULES)?,
            "--report" => report = true,
            other => return Err(format!("`bodies` takes no `{other}`")),
        }
    }
    Ok(Ask::Bodies {
        arch: arch.ok_or("`bodies` needs `--arch <x86-64|aarch64>`")?,
        rule: rule.unwrap_or(Rule::Loops),
        report,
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
